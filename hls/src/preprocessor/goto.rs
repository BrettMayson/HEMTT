use hemtt_workspace::{
    WorkspacePath, position::Position as SourcePosition, reporting::CacheProcessed,
};
use tower_lsp::lsp_types::{GotoDefinitionParams, GotoDefinitionResponse, Location, Position};

use super::PreprocessorAnalyzer;

impl PreprocessorAnalyzer {
    /// Jump from a macro use to its `#define`.
    pub async fn goto_definition(
        &self,
        params: &GotoDefinitionParams,
    ) -> Option<GotoDefinitionResponse> {
        let url = &params.text_document_position_params.text_document.uri;
        let (workspace, source, entry) = self.lookup(url).await?;
        let (definition, _) = definition_at(
            &source,
            params.text_document_position_params.position,
            &entry.cache,
        )?;
        Some(GotoDefinitionResponse::Scalar(Location {
            uri: workspace.to_url(definition.path()),
            range: definition.to_lsp(),
        }))
    }
}

/// The definition of the macro used at `position` in `source`, and the
/// position of that use.
pub fn definition_at<'a>(
    source: &WorkspacePath,
    position: Position,
    processed: &'a CacheProcessed,
) -> Option<(&'a SourcePosition, &'a SourcePosition)> {
    processed.usage.iter().find_map(|(definition, usages)| {
        usages
            .iter()
            .find(|usage| {
                usage.path().as_str() == source.as_str()
                    && usage.start().to_lsp() <= position
                    && position <= usage.end().to_lsp()
            })
            .map(|usage| (definition, usage))
    })
}

#[cfg(test)]
mod tests {
    use hemtt_preprocessor::Processor;
    use tower_lsp::lsp_types::Position;

    use super::definition_at;
    use crate::{sources::SourceSync, workspace::tests::fixture};

    #[test]
    fn finds_macro_definition_from_use() {
        let workspace = fixture("project");
        let source = workspace
            .root()
            .join("addons/valid/macros.sqf")
            .expect("join");
        let processed = Processor::run_with_sources(
            &source,
            &hemtt_common::config::PreprocessorOptions::default(),
            &SourceSync::get().database(),
        )
        .expect("preprocesses")
        .cache();
        // `FUNC` in `[] call FUNC(missing);`
        let (definition, usage) =
            definition_at(&source, Position::new(1, 10), &processed).expect("on FUNC");
        assert_eq!(
            definition.path().as_str(),
            "/addons/valid/script_component.hpp"
        );
        assert_eq!(definition.start().line(), 4);
        assert_eq!(usage.to_lsp().start, Position::new(1, 8));
        assert!(definition_at(&source, Position::new(1, 2), &processed).is_none());
    }
}
