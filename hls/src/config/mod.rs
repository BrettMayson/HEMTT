use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use dashmap::DashMap;
use hemtt_workspace::{WorkspacePath, addons::DefinedFunctions};
use url::Url;

use crate::workspace::EditorWorkspace;

mod lints;

#[derive(Clone)]
pub struct ConfigAnalyzer {
    /// `addon -> checked root -> functions it defines`. An addon can have
    /// several rapified files, each recorded separately so one doesn't
    /// replace another's.
    pub(crate) functions_defined: Arc<DashMap<String, HashMap<WorkspacePath, DefinedFunctions>>>,
}

impl ConfigAnalyzer {
    pub fn get() -> Self {
        static SINGLETON: LazyLock<ConfigAnalyzer> = LazyLock::new(|| ConfigAnalyzer {
            functions_defined: Arc::new(DashMap::new()),
        });
        (*SINGLETON).clone()
    }

    #[allow(clippy::unused_self)]
    pub fn workspace_added(&self, workspace: &EditorWorkspace) {
        lints::workspace_added(workspace);
    }

    #[allow(clippy::unused_self)]
    pub async fn on_save(&self, url: Url) {
        lints::process(url).await;
    }
}
