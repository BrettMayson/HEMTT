mod goto;
mod hover;
mod signature;

use std::sync::{Arc, LazyLock};

use dashmap::{DashMap, mapref::one::Ref};
use hemtt_preprocessor::Processor;
use hemtt_workspace::{
    WorkspacePath,
    reporting::{CacheProcessed, Processed},
};
use tracing::warn;
use url::Url;

use crate::{
    sources::SourceSync,
    workspace::{EditorWorkspace, EditorWorkspaces},
};

pub use goto::definition_at;
pub use signature::find_name;

pub struct ProcessedEntry {
    pub cache: CacheProcessed,
    /// Every file the root included, the root itself among them
    pub sources: Vec<WorkspacePath>,
}

#[derive(Clone)]
pub struct PreprocessorAnalyzer {
    /// The most recent preprocessed output for each root that was checked:
    /// every rapifiable config file, and each open `.sqf` file. Populated by
    /// the lint scans. Used for editor features (goto definition, hover,
    /// signature help) where briefly stale data while a scan is in flight is
    /// acceptable.
    processed: Arc<DashMap<WorkspacePath, ProcessedEntry>>,
}

impl PreprocessorAnalyzer {
    pub fn get() -> Self {
        static SINGLETON: LazyLock<PreprocessorAnalyzer> = LazyLock::new(|| PreprocessorAnalyzer {
            processed: Arc::new(DashMap::new()),
        });
        (*SINGLETON).clone()
    }

    pub fn save_processed(&self, root: WorkspacePath, processed: Processed) {
        let sources = processed.included_files().to_owned();
        self.processed.insert(
            root,
            ProcessedEntry {
                cache: processed.cache(),
                sources,
            },
        );
    }

    /// The preprocessed output that covers `source`: its own, when it is a
    /// root, otherwise that of a root that includes it. A header shared by
    /// configs and scripts prefers a root of its own kind, since the macros
    /// in scope usually differ.
    pub fn for_source(
        &self,
        source: &WorkspacePath,
    ) -> Option<Ref<'_, WorkspacePath, ProcessedEntry>> {
        if let Some(entry) = self.processed.get(source) {
            return Some(entry);
        }
        let is_sqf = |path: &WorkspacePath| path.extension().as_deref() == Some("sqf");
        let want_sqf = is_sqf(source);
        // keys are collected first: taking a shard lock again while iterating
        // can deadlock against a waiting writer
        let mut preferred = None;
        let mut fallback = None;
        for entry in self.processed.iter() {
            if !entry.value().sources.contains(source) {
                continue;
            }
            if is_sqf(entry.key()) == want_sqf {
                preferred = Some(entry.key().clone());
                break;
            }
            fallback.get_or_insert_with(|| entry.key().clone());
        }
        preferred
            .or(fallback)
            .and_then(|key| self.processed.get(&key))
    }

    /// Resolve `url` to its workspace and the processed output covering it.
    pub async fn lookup(
        &self,
        url: &Url,
    ) -> Option<(
        EditorWorkspace,
        WorkspacePath,
        Ref<'_, WorkspacePath, ProcessedEntry>,
    )> {
        let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
        let source = workspace.join_url(url).ok()?;
        let entry = self.for_source(&source)?;
        Some((workspace, source, entry))
    }

    pub fn on_close(&self, url: &Url) {
        let Some(workspace) = EditorWorkspaces::get().guess_workspace(url) else {
            return;
        };
        let Ok(source) = workspace.join_url(url) else {
            return;
        };
        if source.extension().as_deref() == Some("sqf") && self.processed.remove(&source).is_some()
        {
            tracing::debug!("sqf: removed processed cache for {}", source);
        }
    }

    /// Preprocess `url` on demand and return its clean, macro-expanded
    /// output, for the `hemtt/processed` preview command.
    ///
    /// This always recomputes from the current (possibly unsaved) buffer
    /// content through [`SourceSync`], rather than relying on a background
    /// lint scan having already populated a cache, so the preview is never
    /// stale or racy with an in-flight save.
    pub async fn get_processed(&self, url: Url) -> Option<String> {
        let workspace = EditorWorkspaces::get().guess_workspace_retry(&url).await?;
        let source = workspace.join_url(&url).ok()?;
        let root = self.resolve_processing_root(&workspace, &source);
        let config = workspace.config();
        #[allow(clippy::or_fun_call)]
        match Processor::run_with_sources(
            &root,
            config
                .as_ref()
                .map_or(&hemtt_common::config::PreprocessorOptions::default(), |f| {
                    f.preprocessor()
                }),
            &SourceSync::get().database(),
        ) {
            Ok(processed) => Some(processed.cache().output),
            Err((_, e)) => {
                warn!("failed to preprocess {:?}: {:?}", root, e);
                None
            }
        }
    }

    /// Config headers (`.hpp`/`.ext`) aren't independently preprocessable,
    /// they only make sense in the context of the root config that includes
    /// them, while `.sqf` files are always self-contained. Resolves `source`
    /// to whichever file should actually be run through the preprocessor to
    /// preview it.
    fn resolve_processing_root(
        &self,
        workspace: &EditorWorkspace,
        source: &WorkspacePath,
    ) -> WorkspacePath {
        if source.extension().as_deref() == Some("sqf") {
            return source.clone();
        }
        if let Some(entry) = self.for_source(source) {
            return entry.key().clone();
        }
        workspace
            .root()
            .addons()
            .iter()
            .filter_map(|config| workspace.root().join(config.as_str()).ok())
            .find(|config| {
                config.as_str() == source.as_str()
                    || source
                        .as_str()
                        .starts_with(&format!("{}/", config.parent().as_str()))
            })
            .unwrap_or_else(|| source.clone())
    }
}
