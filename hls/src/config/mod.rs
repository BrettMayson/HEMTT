use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use dashmap::DashMap;
use hemtt_workspace::{WorkspacePath, addons::DefinedFunctions};
use tower_lsp::lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position};
use url::Url;

use crate::{
    files::FileCache,
    lexer::{self, Kind, Language},
    sqf::SqfAnalyzer,
    text,
    workspace::{EditorWorkspace, EditorWorkspaces},
};

mod lints;
pub mod properties;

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

    /// Documentation for the property under the cursor.
    #[allow(clippy::unused_self)]
    pub async fn hover(&self, url: &Url, position: Position) -> Option<Hover> {
        if Language::from_url(url)? != Language::Config {
            return None;
        }
        let text = FileCache::get().text(url)?;
        let offset = text::offset_at(&text, position);
        let tokens = lexer::lex(&text, Language::Config);
        let index = tokens
            .iter()
            .position(|t| t.kind == Kind::Word && t.span.start <= offset && offset <= t.span.end)?;
        let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
        let database = SqfAnalyzer::get().get_database(&workspace).ok()?;
        let value = properties::hover(&database, &text, &tokens, index)?;
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range: Some(text::range_at(&text, &tokens[index].span)),
        })
    }

    #[allow(clippy::unused_self)]
    pub async fn on_save(&self, workspace: EditorWorkspace, changed: &[Url]) {
        lints::process(workspace, changed).await;
    }
}
