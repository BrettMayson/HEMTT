//! What the config and sqf checks share: running the preprocessor over the
//! live buffers, and turning codes into per-file LSP diagnostics.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
};

use dashmap::DashMap;

use hemtt_common::config::{PreprocessorOptions, ProjectConfig};
use hemtt_preprocessor::Processor;
use hemtt_workspace::{
    HeldWorkspace, WorkspacePath,
    reporting::{Code, Processed, WorkspaceFiles},
};
use tokio::task::JoinSet;
use tower_lsp::lsp_types::Diagnostic;
use tracing::{debug, warn};
use url::Url;

use crate::{diag_manager::DiagManager, sources::SourceSync, text, workspace::EditorWorkspace};

pub type FileDiagnostics = HashMap<WorkspacePath, Vec<Diagnostic>>;

/// Preprocess `source` from the open buffers, falling back to disk.
///
/// On failure, the preprocessor's error is added to `diags`, and the files it
/// got through are returned as the error, so the file is still rechecked when
/// one of them changes.
pub fn preprocess(
    source: &WorkspacePath,
    config: Option<&ProjectConfig>,
    diags: &mut FileDiagnostics,
) -> Result<Processed, Vec<WorkspacePath>> {
    let default = PreprocessorOptions::default();
    let options = config.map_or(&default, ProjectConfig::preprocessor);
    Processor::run_with_sources(source, options, &SourceSync::get().database()).map_err(
        |(sources, err)| {
            debug!("failed to preprocess {source}: {err:?}");
            if let hemtt_preprocessor::Error::Code(code) = err {
                push(code.as_ref(), &files(), diags);
            }
            sources
        },
    )
}

/// Add the diagnostics of `codes` to `diags`, by file.
pub fn push_all(codes: &[Arc<dyn Code>], diags: &mut FileDiagnostics) {
    let files = files();
    for code in codes {
        push(code.as_ref(), &files, diags);
    }
}

/// Positions are computed against the content that was checked, the open
/// buffers included, not against what is on disk.
fn files() -> WorkspaceFiles {
    WorkspaceFiles::with_database(SourceSync::get().database())
}

fn push(code: &dyn Code, files: &WorkspaceFiles, diags: &mut FileDiagnostics) {
    let Some(diag) = code.diagnostic() else {
        return;
    };
    // a diagnostic inside a vendored include is not actionable from the
    // project, so it is not shown
    if diag.labels.iter().all(|l| l.file().is_include()) {
        return;
    }
    let mut lsp = diag.to_lsp(files);
    if let [(_, lsp_diag)] = lsp.as_mut_slice()
        && let Some(fix) = Fix::of(&diag, files)
    {
        lsp_diag.data = serde_json::to_value(fix).ok();
    }
    for (file, diag) in lsp {
        diags.entry(file).or_default().push(diag);
    }
}

/// A lint's suggestion, which replaces the code it flags, carried in the LSP
/// diagnostic's `data` so a code action can apply it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fix {
    pub replacement: String,
    /// What is replaced, which can be more than what is flagged
    pub range: tower_lsp::lsp_types::Range,
    /// The code in the range when it was checked. The fix only applies while
    /// the buffer still holds exactly this, so a fix for code that has since
    /// been edited can't mangle the new code.
    pub original: String,
}

impl Fix {
    fn of(diag: &hemtt_workspace::reporting::Diagnostic, files: &WorkspaceFiles) -> Option<Self> {
        let fix = hemtt_workspace::reporting::Fix::of(diag, files)?;
        Some(Self {
            range: text::range_at(&files.content(&fix.file), &fix.range),
            replacement: fix.replacement,
            original: fix.original,
        })
    }
}

/// One run of a check, so the results of an older run that finishes late
/// don't replace those of a newer one. Checks overlap whenever a file is
/// edited while it is being checked.
///
/// It is started when the check is queued, so a check that was replaced before
/// its turn came doesn't have to run at all.
pub struct Ticket {
    key: String,
    seq: u64,
}

static SEQ: AtomicU64 = AtomicU64::new(0);
static LATEST: LazyLock<DashMap<String, u64>> = LazyLock::new(DashMap::new);

impl Ticket {
    /// Start a run of the check stored under `key`, such as
    /// `sqf:/addons/main/fnc_a.sqf`.
    pub fn begin(key: String) -> Self {
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        LATEST.insert(key.clone(), seq);
        Self { key, seq }
    }

    /// `false` once a newer run of the same check has started.
    pub fn is_current(&self) -> bool {
        LATEST
            .get(&self.key)
            .is_some_and(|latest| *latest == self.seq)
    }

    /// Replace everything stored for this check with `diags`, unless a newer
    /// run has started, whose results win.
    pub fn store(&self, workspace: &EditorWorkspace, diags: FileDiagnostics) {
        if !self.is_current() {
            debug!("discarding stale results for {}", self.key);
            return;
        }
        let Some(manager) = DiagManager::get() else {
            warn!("failed to get diag manager");
            return;
        };
        manager.clear_current(&self.key);
        for (file, diags) in diags {
            manager.set_current(self.key.clone(), &workspace.to_url(&file), diags);
        }
    }
}

/// `true` for a file that configures the project, so every check depends on
/// it: `.hemtt/project.toml`, launch configs, custom commands and the like.
pub fn is_project_file(url: &Url) -> bool {
    url.path().contains("/.hemtt/")
}

/// The workspace paths of `urls`, without those that aren't in the workspace.
pub fn paths(workspace: &EditorWorkspace, urls: &[Url]) -> HashSet<WorkspacePath> {
    urls.iter()
        .filter_map(|url| {
            workspace
                .join_url(url)
                .inspect_err(|e| warn!("failed to join {url} in {}: {e}", workspace.url()))
                .ok()
        })
        .collect()
}

/// The checked files that are, or included, one of the `changed` files.
pub fn affected(
    checked: &HashMap<WorkspacePath, Vec<WorkspacePath>>,
    changed: &HashSet<WorkspacePath>,
) -> HashSet<WorkspacePath> {
    checked
        .iter()
        .filter(|(path, sources)| {
            changed.contains(*path) || sources.iter().any(|source| changed.contains(source))
        })
        .map(|(path, _)| path.clone())
        .collect()
}

/// Publish the diagnostics once every check of a batch is done. What they read
/// from disk is shared until then.
pub fn sync_when_done(checks: JoinSet<()>, held: HeldWorkspace) {
    tokio::spawn(async move {
        checks.join_all().await;
        drop(held);
        if let Some(manager) = DiagManager::get() {
            manager.sync().await;
        }
    });
}

/// The addon a workspace path is in: `/addons/main/x.sqf` => `main`.
pub fn addon_name(source: &WorkspacePath) -> Option<&str> {
    let mut parts = source.as_str().split('/');
    parts.next()?;
    let folder = parts.next()?;
    if folder != "addons" && folder != "optionals" {
        return None;
    }
    parts.next().filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use hemtt_workspace::reporting::{Diagnostic, Label, WorkspaceFiles};

    use super::Fix;
    use crate::workspace::tests::fixture;

    #[test]
    fn fixes_the_primary_label() {
        let file = fixture("project")
            .root()
            .join("addons/valid/script.sqf")
            .expect("join");
        let source = file.read_to_string().expect("read");
        let fixed =
            |diag: &Diagnostic| Fix::of(diag, &WorkspaceFiles::new()).map(|fix| fix.original);
        let diag = Diagnostic::new("L-S60", "x")
            .with_label(Label::primary(file.clone(), 0..4))
            .with_suggestion("\"BLUE\"");
        assert_eq!(fixed(&diag).as_deref(), Some(&source[0..4]));
        // where the value is used
        let diag = diag.with_label(Label::secondary(file.clone(), 5..6));
        assert_eq!(fixed(&diag).as_deref(), Some(&source[0..4]));
        // which one is meant can't be told
        let diag = diag.with_label(Label::primary(file, 7..8));
        assert_eq!(fixed(&diag), None);
    }
}
