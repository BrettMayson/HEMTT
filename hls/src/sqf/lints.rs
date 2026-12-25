use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use hemtt_sqf::parser::database::Database;
use hemtt_workspace::{WorkspacePath, addons::Addon};
use tokio::{sync::RwLock, task::JoinSet};
use tracing::{debug, warn};
use url::Url;

use crate::{
    diag_manager::DiagManager,
    files::FileCache,
    lint::{self, FileDiagnostics, Ticket},
    preprocessor::PreprocessorAnalyzer,
    sources::SourceSync,
    workspace::{EditorWorkspace, EditorWorkspaces},
};

use super::SqfAnalyzer;

/// The files each checked `.sqf` included, so a change to any of them
/// rechecks it.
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

/// The [`Addon`] a workspace path belongs to, or `None` if it belongs to none.
fn addon_for(workspace: &EditorWorkspace, path: &WorkspacePath) -> Option<Arc<Addon>> {
    let location = if path.as_str().starts_with("/addons/") {
        hemtt_workspace::addons::Location::Addons
    } else if path.as_str().starts_with("/optionals/") {
        hemtt_workspace::addons::Location::Optionals
    } else {
        debug!("not linting `{path}`, not in `addons/` or `optionals/`");
        return None;
    };
    let Some(name) = lint::addon_name(path) else {
        debug!("not linting `{path}`, no addon name in path");
        return None;
    };
    match Addon::new(workspace.root_disk(), name.to_string(), location) {
        Ok(addon) => Some(Arc::new(addon)),
        Err(e) => {
            debug!("not linting `{path}`, failed to create addon: {e}");
            None
        }
    }
}

fn check_addons(workspace: &EditorWorkspace, database: &Arc<Database>) {
    debug!("sqf: checking addons");
    let mut futures = JoinSet::new();
    for addon in workspace.root().addons() {
        let Ok(source) = workspace.root().join(addon.as_str()) else {
            warn!("failed to join addon {:?}", addon);
            continue;
        };
        let Some(addon) = addon_for(workspace, &source) else {
            continue;
        };
        for file in source.parent().walk_dir().unwrap_or_default() {
            if hemtt_sqf::is_compilation_unit(&file) {
                futures.spawn(check_sqf(
                    file,
                    addon.clone(),
                    workspace.clone(),
                    database.clone(),
                ));
            } else if hemtt_fsm::is_fsm(&file) {
                futures.spawn(check_fsm(
                    file,
                    addon.clone(),
                    workspace.clone(),
                    database.clone(),
                ));
            }
        }
    }
    sync_when_done(futures);
}

fn sync_when_done(futures: JoinSet<()>) {
    tokio::spawn(async move {
        futures.join_all().await;
        if let Some(manager) = DiagManager::get() {
            manager.sync().await;
        }
    });
}

async fn check_sqf(
    source: WorkspacePath,
    addon: Arc<Addon>,
    workspace: EditorWorkspace,
    database: Arc<Database>,
) {
    let ticket = Ticket::begin(format!("sqf:{}", source.as_str()));
    let config = workspace.config();
    let mut diags = FileDiagnostics::new();
    let sources = match lint::preprocess(&source, config.as_deref(), &mut diags) {
        Ok(processed) => {
            let checked = hemtt_sqf::check::check(
                &processed,
                config.as_deref(),
                &addon,
                &source,
                database,
                None,
            );
            lint::push_all(&checked.codes, &mut diags);
            if let Some(report) = checked.report {
                SqfAnalyzer::get()
                    .functions_defined
                    .entry(addon.name().to_string())
                    .or_default()
                    .insert(source.clone(), report.functions_defined().clone());
            }
            let sources = processed.included_files().to_owned();
            if ticket.is_current() && FileCache::get().is_open(&workspace.to_url(&source)) {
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

async fn check_fsm(
    source: WorkspacePath,
    addon: Arc<Addon>,
    workspace: EditorWorkspace,
    database: Arc<Database>,
) {
    let ticket = Ticket::begin(format!("sqf:{}", source.as_str()));
    let mut diags = FileDiagnostics::new();
    let included = match hemtt_fsm::check(
        &source,
        workspace.config().as_deref(),
        &SourceSync::get().database(),
        &addon,
        &database,
        None,
    ) {
        Ok(checked) => {
            lint::push_all(&checked.codes, &mut diags);
            checked.included
        }
        Err(e) => {
            debug!("failed to check {source}: {e:?}");
            Vec::new()
        }
    };
    // a fix for SQF has the wrong quotes for a string
    for diag in diags.values_mut().flatten() {
        diag.data = None;
    }
    ticket.store(&workspace, diags);
    Cache::get().files.write().await.insert(source, included);
}

impl SqfAnalyzer {
    pub fn check_lints(&self, workspace: &EditorWorkspace) {
        let database = match self.get_database(workspace) {
            Ok(database) => database,
            Err(e) => {
                warn!("not linting sqf, failed to build the command database: {e}");
                return;
            }
        };
        check_addons(workspace, &database);
    }

    pub async fn partial_recheck_lints(&self, url: Url, dependents: bool) {
        let Some(workspace) = EditorWorkspaces::get().guess_workspace_retry(&url).await else {
            return;
        };
        if lint::is_project_file(&url) {
            // custom commands and lint settings live here, so the database
            // is rebuilt and everything is checked again
            self.forget_database(&workspace);
            self.check_lints(&workspace);
            return;
        }
        let Ok(saved) = workspace.join_url(&url) else {
            warn!(
                "Failed to join URL {:?} in workspace {:?}",
                url,
                workspace.url()
            );
            return;
        };
        let mut recheck = if dependents {
            Cache::get()
                .files
                .read()
                .await
                .iter()
                .filter(|(path, sources)| **path == saved || sources.contains(&saved))
                .map(|(path, _)| path.clone())
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        // `saved` is its own compilation unit, so it is always rechecked
        // directly, even when it isn't yet a known cache key - a new file,
        // the new path of a rename, or a first `didOpen`.
        if !recheck.contains(&saved)
            && (hemtt_sqf::is_compilation_unit(&saved) || hemtt_fsm::is_fsm(&saved))
        {
            recheck.push(saved);
        }
        let database = match self.get_database(&workspace) {
            Ok(database) => database,
            Err(e) => {
                warn!("not linting sqf, failed to build the command database: {e}");
                return;
            }
        };
        let mut futures = JoinSet::new();
        for path in recheck {
            let Some(addon) = addon_for(&workspace, &path) else {
                continue;
            };
            if hemtt_fsm::is_fsm(&path) {
                futures.spawn(check_fsm(path, addon, workspace.clone(), database.clone()));
            } else {
                futures.spawn(check_sqf(path, addon, workspace.clone(), database.clone()));
            }
        }
        sync_when_done(futures);
    }

    /// Forget everything recorded about a file that no longer exists.
    pub async fn forget(&self, url: &Url) {
        let Some(workspace) = EditorWorkspaces::get().guess_workspace(url) else {
            return;
        };
        let Ok(path) = workspace.join_url(url) else {
            return;
        };
        if Cache::get().files.write().await.remove(&path).is_some() {
            Ticket::begin(format!("sqf:{}", path.as_str()))
                .store(&workspace, FileDiagnostics::new());
        }
        if let Some(addon) = lint::addon_name(&path)
            && let Some(mut functions) = self.functions_defined.get_mut(addon)
        {
            functions.remove(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::addon_for;
    use crate::workspace::tests::fixture;

    #[test]
    fn addon_in_addons() {
        let workspace = fixture("project");
        let path = workspace
            .root()
            .join("addons/valid/script.sqf")
            .expect("join");
        let addon = addon_for(&workspace, &path).expect("addons/valid is a valid addon");
        assert_eq!(addon.name(), "valid");
        assert_eq!(addon.location(), &hemtt_workspace::addons::Location::Addons);
    }

    #[test]
    fn addon_missing_prefix() {
        let workspace = fixture("project");
        let path = workspace
            .root()
            .join("addons/noprefix/script.sqf")
            .expect("join");
        assert!(addon_for(&workspace, &path).is_none());
    }

    #[test]
    fn no_addon_for_addons_root() {
        let workspace = fixture("project");
        let path = workspace.root().join("addons/stray.sqf").expect("join");
        assert!(addon_for(&workspace, &path).is_none());
    }

    /// Regression for #1307: a loose `.sqf` in an otherwise complete project.
    #[test]
    fn regression_1307_loose_sqf_in_valid_project() {
        let workspace = fixture("project");
        for file in ["tools/loose.sqf", "loose.sqf"] {
            let path = workspace.root().join(file).expect("join");
            assert!(
                addon_for(&workspace, &path).is_none(),
                "{file} should not resolve to an addon"
            );
        }
    }

    /// Regression for #1303: a folder that is not a HEMTT project at all.
    #[test]
    fn regression_1303_sqf_without_project() {
        let workspace = fixture("plain");
        let path = workspace.root().join("scripts/loose.sqf").expect("join");
        assert!(addon_for(&workspace, &path).is_none());
    }

    /// Regression for #1258: the old path of a rename, which no longer exists.
    #[test]
    fn regression_1258_renamed_sqf() {
        let workspace = fixture("plain");
        let path = workspace.root().join("scripts/gone.sqf").expect("join");
        assert!(!path.exists().expect("exists"));
        assert!(addon_for(&workspace, &path).is_none());
    }
}
