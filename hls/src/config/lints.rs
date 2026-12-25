use std::{path::Path, sync::LazyLock};

use hemtt_workspace::{
    WorkspacePath,
    addons::{Addon, Location},
};
use tokio::task::JoinSet;
use tracing::warn;
use url::Url;

use crate::{
    config::ConfigAnalyzer,
    lint::{self, Checked, FileDiagnostics, Ticket},
    preprocessor::PreprocessorAnalyzer,
    workspace::EditorWorkspace,
};

static CHECKED: LazyLock<Checked> = LazyLock::new(|| Checked::new("config"));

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
            futures.spawn(check_addon(
                CHECKED.ticket(&source),
                source,
                workspace.clone(),
            ));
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
    CHECKED.insert(&ticket, sources).await;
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
    let recheck = CHECKED.affected(&workspace, &changed).await;
    let mut futures = JoinSet::new();
    for path in recheck {
        futures.spawn(check_addon(CHECKED.ticket(&path), path, workspace.clone()));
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
