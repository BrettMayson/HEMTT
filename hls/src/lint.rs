//! What the config and sqf checks share: running the preprocessor over the
//! live buffers, and turning codes into per-file LSP diagnostics.

use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
};

use dashmap::DashMap;

use hemtt_common::config::{PreprocessorOptions, ProjectConfig};
use hemtt_preprocessor::Processor;
use hemtt_workspace::{
    WorkspacePath,
    reporting::{Code, Processed, WorkspaceFiles},
};
use tower_lsp::lsp_types::Diagnostic;
use tracing::{debug, warn};
use url::Url;

use crate::{diag_manager::DiagManager, sources::SourceSync, workspace::EditorWorkspace};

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
        && let Some(fix) = Fix::of(&diag)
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
    /// The flagged code when it was checked. The fix only applies while the
    /// buffer still holds exactly this, so a fix for code that has since
    /// been edited can't mangle the new code.
    pub original: String,
}

impl Fix {
    fn of(diag: &hemtt_workspace::reporting::Diagnostic) -> Option<Self> {
        let (label, suggestion) = fixable(diag)?;
        let (_, snapshot) = SourceSync::get()
            .database()
            .source_for_path(label.file())
            .ok()?;
        let original = snapshot.content().get(label.range().clone())?.to_string();
        if original.is_empty() || original == *suggestion {
            return None;
        }
        Some(Self {
            replacement: suggestion.clone(),
            original,
        })
    }
}

/// The label a diagnostic's only suggestion replaces: its only primary one.
/// Secondary labels, such as where a value is used, are context and aren't
/// shown as diagnostics of their own.
fn fixable(
    diag: &hemtt_workspace::reporting::Diagnostic,
) -> Option<(&hemtt_workspace::reporting::Label, &String)> {
    let [suggestion] = diag.suggestions.as_slice() else {
        return None;
    };
    let mut primary = diag.labels.iter().filter(|label| label.is_primary());
    let label = primary.next()?;
    primary.next().is_none().then_some((label, suggestion))
}

/// One run of a check, so the results of an older run that finishes late
/// don't replace those of a newer one. Checks overlap whenever a file is
/// edited while it is being checked.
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
    use hemtt_workspace::reporting::{Diagnostic, Label};

    use super::fixable;
    use crate::workspace::tests::fixture;

    #[test]
    fn fixes_the_primary_label() {
        let file = fixture("project")
            .root()
            .join("addons/valid/script.sqf")
            .expect("join");
        let fixed = |diag: &Diagnostic| fixable(diag).map(|(label, _)| label.range().clone());
        let diag = Diagnostic::new("L-S60", "x")
            .with_label(Label::primary(file.clone(), 10..16))
            .with_suggestion("\"BLUE\"");
        assert_eq!(fixed(&diag), Some(10..16));
        // where the value is used
        let diag = diag.with_label(Label::secondary(file.clone(), 30..35));
        assert_eq!(fixed(&diag), Some(10..16));
        // which one is meant can't be told
        let diag = diag.with_label(Label::primary(file, 40..45));
        assert_eq!(fixed(&diag), None);
    }
}
