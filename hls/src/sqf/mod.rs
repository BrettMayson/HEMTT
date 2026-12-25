mod compiled;
pub mod events;
mod goto;
pub mod hover;
mod inlay;
mod lints;
mod locals;
pub mod rename;

pub use locals::is_private_name;
mod signature;
pub mod values;

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use dashmap::DashMap;
use hemtt_sqf::parser::database::Database;
use hemtt_workspace::{WorkspacePath, addons::DefinedFunctions};
use url::Url;

use crate::workspace::{EditorWorkspace, EditorWorkspaces};

#[derive(Clone)]
pub struct SqfAnalyzer {
    databases: Arc<DashMap<EditorWorkspace, Arc<Database>>>,
    /// `addon -> checked file -> functions it defines`
    pub(crate) functions_defined: Arc<DashMap<String, HashMap<WorkspacePath, DefinedFunctions>>>,
}

impl SqfAnalyzer {
    pub fn get() -> Self {
        static SINGLETON: LazyLock<SqfAnalyzer> = LazyLock::new(|| SqfAnalyzer {
            databases: Arc::new(DashMap::new()),
            functions_defined: Arc::new(DashMap::new()),
        });
        (*SINGLETON).clone()
    }

    pub fn workspace_added(&self, workspace: &EditorWorkspace) {
        self.check_lints(workspace);
    }

    /// Recheck files of a workspace, and every file that includes one of them.
    pub async fn on_save(&self, workspace: EditorWorkspace, changed: &[Url]) {
        self.partial_recheck_lints(workspace, changed, true).await;
    }

    /// Recheck `url` alone, while it is being edited. Files that include it
    /// are left until it is saved, so typing in a shared header doesn't
    /// recheck everything that uses it on every pause.
    pub async fn on_edit(&self, url: Url) {
        if let Some(workspace) = EditorWorkspaces::get().guess_workspace_retry(&url).await {
            self.partial_recheck_lints(workspace, &[url], false).await;
        }
    }

    /// Drop the cached command database, so the next use rebuilds it with
    /// the project's current custom commands.
    pub fn forget_database(&self, workspace: &EditorWorkspace) {
        self.databases.remove(workspace);
    }

    /// The command database for a workspace, including its custom commands.
    ///
    /// Falling back to [`Database::a3`] would drop the workspace's custom
    /// commands, and the parser treats an unknown identifier as a variable, so
    /// every use of one would produce a false diagnostic. Reporting nothing is
    /// better than reporting wrong.
    pub(crate) fn get_database(
        &self,
        workspace: &EditorWorkspace,
    ) -> Result<Arc<Database>, hemtt_sqf::Error> {
        if let Some(database) = self.databases.get(workspace) {
            return Ok(database.clone());
        }
        let database = Arc::new(Database::a3_with_workspace(workspace.root(), false)?);
        self.databases
            .insert(workspace.clone(), Arc::clone(&database));
        Ok(database)
    }
}

#[cfg(test)]
mod tests {
    use super::SqfAnalyzer;
    use crate::workspace::tests::fixture;

    #[test]
    fn database_is_cached_per_workspace() {
        let analyzer = SqfAnalyzer::get();
        let workspace = fixture("project");
        let first = analyzer.get_database(&workspace).expect("builds");
        let second = analyzer.get_database(&workspace).expect("builds");
        assert!(std::sync::Arc::ptr_eq(&first, &second));
    }

    /// A folder with no project has no custom commands to load.
    #[test]
    fn database_without_project() {
        SqfAnalyzer::get()
            .get_database(&fixture("plain"))
            .expect("builds");
    }

    /// A custom command that cannot be read used to fall back to the stock
    /// database, which drops every custom command the project defines and so
    /// reports uses of them as variables. Nothing must be linted instead.
    #[test]
    fn database_with_unreadable_custom_command() {
        let Err(error) = SqfAnalyzer::get().get_database(&fixture("badcommands")) else {
            panic!("bad.txt is not valid utf-8, the database should not build");
        };
        assert!(
            matches!(error, hemtt_sqf::Error::CustomCommandIo(_)),
            "{error:?}"
        );
    }
}
