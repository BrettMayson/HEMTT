use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, LazyLock},
};

use hemtt_workspace::{
    WorkspacePath,
    addons::{Addon, Location},
};
use tokio::{sync::RwLock, task::JoinSet};
use tracing::warn;
use url::Url;

use crate::{
    config::ConfigAnalyzer,
    lint::{self, FileDiagnostics, Ticket},
    preprocessor::PreprocessorAnalyzer,
    workspace::EditorWorkspace,
};

/// The files each checked root included, so a change to any of them rechecks
/// the root.
#[derive(Clone)]
struct Cache {
    files: Arc<RwLock<HashMap<WorkspacePath, Vec<WorkspacePath>>>>,
}

impl Cache {
    pub fn get() -> Self {
        static SINGLETON: LazyLock<Cache> = LazyLock::new(|| Cache {
            files: Arc::new(RwLock::new(HashMap::new())),
        });
        (*SINGLETON).clone()
    }
}

fn check_addons(workspace: &EditorWorkspace) {
    let held = workspace.root().hold_afresh();
    let mut futures = JoinSet::new();
    // Every rapifiable file, not just `config.cpp`, and honouring the addon's
    // `rapify` settings - the same set the CLI checks
    let addons = scan(workspace.root_disk());
    for addon in addons {
        let files = match hemtt_config::files::checkable(workspace.root(), &addon) {
            Ok(files) => files,
            Err(e) => {
                warn!("not checking `{}`: {e}", addon.folder());
                continue;
            }
        };
        for source in files {
            futures.spawn(check_addon(ticket(&source), source, workspace.clone()));
        }
    }
    lint::sync_when_done(futures, held);
}

/// Every addon in the project. The CLI refuses to build when one addon is
/// invalid, but an editor should keep checking the others: when the strict
/// scan fails, each addon folder is opened on its own and those that fail
/// are skipped.
fn scan(root: &Path) -> Vec<Addon> {
    match Addon::scan(root) {
        Ok(addons) => addons,
        Err(e) => {
            warn!("failed to scan addons, checking them one by one: {e}");
            [Location::Addons, Location::Optionals]
                .into_iter()
                .flat_map(|location| {
                    fs_err::read_dir(root.join(location.to_string()))
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter(|entry| entry.path().is_dir())
                        .filter_map(move |entry| {
                            let name = entry.file_name().to_string_lossy().to_string();
                            Addon::new(root, name, location)
                                .inspect_err(|e| warn!("not checking addon: {e}"))
                                .ok()
                        })
                })
                .collect()
        }
    }
}

fn ticket(source: &WorkspacePath) -> Ticket {
    Ticket::begin(format!("config:{}", source.as_str()))
}

async fn check_addon(ticket: Ticket, source: WorkspacePath, workspace: EditorWorkspace) {
    if !ticket.is_current() {
        return;
    }
    let config = workspace.config();
    let mut diags = FileDiagnostics::new();
    let sources = match lint::preprocess(&source, config.as_deref(), &mut diags) {
        Ok(processed) => {
            let checked = hemtt_config::check::check(&processed, config.as_deref());
            lint::push_all(&checked.codes, &mut diags);
            if let Some(report) = checked.config
                && let Some(addon) = lint::addon_name(&source)
            {
                ConfigAnalyzer::get()
                    .functions_defined
                    .entry(addon.to_string())
                    .or_default()
                    .insert(source.clone(), report.functions_defined().clone());
            }
            let sources = processed.included_files().to_owned();
            if ticket.is_current() {
                PreprocessorAnalyzer::get().save_processed(source.clone(), processed);
            }
            sources
        }
        Err(sources) => sources,
    };
    ticket.store(&workspace, diags);
    let cache = Cache::get();
    if sources.is_empty() {
        cache.files.write().await.remove(&source);
    } else {
        cache.files.write().await.insert(source, sources);
    }
}

pub fn workspace_added(workspace: &EditorWorkspace) {
    check_addons(workspace);
}

/// Recheck every root that is, or includes, one of the `changed` files.
pub async fn process(workspace: EditorWorkspace, changed: &[Url]) {
    if changed.iter().any(lint::is_project_file) {
        // the project config can change which files are checked at all
        check_addons(&workspace);
        return;
    }
    let held = workspace.root().hold_afresh();
    let changed = lint::paths(&workspace, changed);
    let recheck = lint::affected(&*Cache::get().files.read().await, &changed);
    let mut futures = JoinSet::new();
    for path in recheck {
        futures.spawn(check_addon(ticket(&path), path, workspace.clone()));
    }
    lint::sync_when_done(futures, held);
}

#[cfg(test)]
mod tests {
    use super::scan;
    use crate::workspace::tests::fixture_path;

    /// `noprefix` has no prefix file, which fails the strict scan; `valid`
    /// must still be checked.
    #[test]
    fn one_invalid_addon_does_not_stop_the_rest() {
        let names: Vec<_> = scan(&fixture_path("project"))
            .iter()
            .map(|a| a.name().to_string())
            .collect();
        assert_eq!(names, vec!["valid"]);
    }
}
