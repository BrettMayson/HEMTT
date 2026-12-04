use tower_lsp::lsp_types::{GotoDefinitionResponse, Location, Position, Range};
use url::Url;

use crate::{files::FileCache, functions, lexer::Language, text, workspace::EditorWorkspaces};

use super::{SqfAnalyzer, locals};

impl SqfAnalyzer {
    /// Jump from a private variable to where it is declared, or from a
    /// function reference (`FUNC(name)`, `EFUNC(addon,name)` or the full
    /// `prefix_addon_fnc_name`) to the function's file.
    ///
    /// Returns `None` otherwise, so the caller can fall back to the macro
    /// definition lookup.
    #[allow(clippy::unused_self)]
    pub async fn goto_definition(
        &self,
        url: &Url,
        position: Position,
    ) -> Option<GotoDefinitionResponse> {
        let language = Language::from_url(url)?;
        let text = FileCache::get().text(url)?;
        let offset = text::offset_at(&text, position);
        if language == Language::Sqf
            && let Some((name, _)) = locals::name_at(&text, offset)
        {
            let span = locals::definition(&text, &name)?;
            return Some(GotoDefinitionResponse::Scalar(Location {
                uri: url.clone(),
                range: text::range_at(&text, &span),
            }));
        }
        let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
        let source = workspace.join_url(url).ok()?;
        let (path, _) = functions::at(&workspace, &source, &text, offset)?;
        Some(GotoDefinitionResponse::Scalar(Location {
            uri: workspace.to_url(&path),
            range: Range::default(),
        }))
    }
}
