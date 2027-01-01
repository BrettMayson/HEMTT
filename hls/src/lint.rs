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
use tokio::{sync::RwLock, task::JoinSet};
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
    // project, so it is not shown, also filter CodeS04CommandCase from includes
    if diag.labels.iter().all(|l| l.file().is_include()) || code.include() {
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
/// its turn came doesn't have to run at all. It is dropped when the check is
/// done, and what the file included is recorded.
pub struct Ticket {
    check: Check,
    seq: u64,
}

/// What is checked, and as what: `sqf` or `config`
type Check = (&'static str, WorkspacePath);

static SEQ: AtomicU64 = AtomicU64::new(0);
/// The latest run of each check that isn't done
static RUNNING: LazyLock<DashMap<Check, u64>> = LazyLock::new(DashMap::new);

impl Ticket {
    /// Start a run of the check of a file.
    pub fn begin(kind: &'static str, source: &WorkspacePath) -> Self {
        let check = (kind, source.clone());
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        RUNNING.insert(check.clone(), seq);
        Self { check, seq }
    }

    /// `false` once a newer run of the same check has started.
    pub fn is_current(&self) -> bool {
        RUNNING
            .get(&self.check)
            .is_some_and(|latest| *latest == self.seq)
    }

    /// What the diagnostics are stored under, such as
    /// `sqf:/addons/main/fnc_a.sqf`.
    fn key(&self) -> String {
        format!("{}:{}", self.check.0, self.check.1.as_str())
    }

    /// Replace everything stored for this check with `diags`, unless a newer
    /// run has started, whose results win.
    pub fn store(&self, workspace: &EditorWorkspace, diags: FileDiagnostics) {
        if !self.is_current() {
            debug!("discarding stale results for {}", self.key());
            return;
        }
        let Some(manager) = DiagManager::get() else {
            warn!("failed to get diag manager");
            return;
        };
        let key = self.key();
        manager.clear_current(&key);
        for (file, diags) in diags {
            manager.set_current(key.clone(), &workspace.to_url(&file), diags);
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        RUNNING.remove_if(&self.check, |_, latest| *latest == self.seq);
    }
}

/// The files each checked file included, so a change to any of them rechecks
/// it.
pub struct Checked {
    kind: &'static str,
    files: RwLock<HashMap<WorkspacePath, Vec<WorkspacePath>>>,
}

impl Checked {
    pub fn new(kind: &'static str) -> Self {
        Self {
            kind,
            files: RwLock::default(),
        }
    }

    pub fn ticket(&self, source: &WorkspacePath) -> Ticket {
        Ticket::begin(self.kind, source)
    }

    /// Record what a file included, unless a newer run has started.
    pub async fn insert(&self, ticket: &Ticket, included: Vec<WorkspacePath>) {
        let mut files = self.files.write().await;
        if !ticket.is_current() {
            return;
        }
        if included.is_empty() {
            files.remove(&ticket.check.1);
        } else {
            files.insert(ticket.check.1.clone(), included);
        }
    }

    /// Forget a file, returns if it was known.
    pub async fn remove(&self, source: &WorkspacePath) -> bool {
        self.files.write().await.remove(source).is_some()
    }

    /// The files of a workspace that are, or included, one of the `changed`
    /// files. Files that are still being checked are too, what they include is
    /// not known yet and they may have read a file before it changed.
    pub async fn affected(
        &self,
        workspace: &EditorWorkspace,
        changed: &HashSet<WorkspacePath>,
    ) -> HashSet<WorkspacePath> {
        if changed.is_empty() {
            return HashSet::new();
        }
        // before what is recorded, or a check that is done in between is in neither
        let mut affected: HashSet<_> = RUNNING
            .iter()
            .map(|check| check.key().clone())
            .filter(|(kind, path)| {
                *kind == self.kind && path.workspace() == workspace.root().workspace()
            })
            .map(|(_, path)| path)
            .collect();
        affected.extend(
            self.files
                .read()
                .await
                .iter()
                .filter(|(path, sources)| {
                    changed.contains(*path) || sources.iter().any(|source| changed.contains(source))
                })
                .map(|(path, _)| path.clone()),
        );
        affected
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

    use super::{Checked, Fix};
    use crate::workspace::tests::fixture;

    #[tokio::test]
    async fn running_checks_are_affected() {
        let checked = Checked::new("running_checks_are_affected");
        let workspace = fixture("project");
        let join = |path: &str| workspace.root().join(path).expect("join");
        let (script, header, other) = (join("a.sqf"), join("a.hpp"), join("b.hpp"));
        let (header, other) = ([header].into(), [other].into());

        let ticket = checked.ticket(&script);
        assert!(checked.affected(&workspace, &other).await.contains(&script));
        // the project can be open in more than one workspace
        let elsewhere = fixture("plain");
        assert!(checked.affected(&elsewhere, &other).await.is_empty());

        // done, what it includes is known
        checked.insert(&ticket, vec![join("a.hpp")]).await;
        drop(ticket);
        assert!(checked.affected(&workspace, &other).await.is_empty());
        assert!(
            checked
                .affected(&workspace, &header)
                .await
                .contains(&script)
        );

        // an older run that is done last doesn't replace what is known
        let old = checked.ticket(&script);
        let new = checked.ticket(&script);
        checked.insert(&new, vec![join("b.hpp")]).await;
        drop(new);
        assert!(!old.is_current());
        checked.insert(&old, vec![join("a.hpp")]).await;
        drop(old);
        assert!(checked.affected(&workspace, &header).await.is_empty());
        assert!(checked.affected(&workspace, &other).await.contains(&script));
    }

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
