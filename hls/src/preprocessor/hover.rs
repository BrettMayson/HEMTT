use std::sync::Arc;

use hemtt_workspace::reporting::{Definition, Token};
use tower_lsp::lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position};
use url::Url;

use super::{PreprocessorAnalyzer, definition_at};

impl PreprocessorAnalyzer {
    /// Show the `#define` behind a macro use.
    pub async fn hover(&self, url: &Url, position: Position) -> Option<Hover> {
        let (_, source, entry) = self.lookup(url).await?;
        let (definition, usage) = definition_at(&source, position, &entry.cache)?;
        let (name, def) = entry.cache.macros.iter().find_map(|(name, defs)| {
            defs.iter()
                .find(|(pos, _)| pos == definition)
                .map(|(_, def)| (name, def))
        })?;
        let value = format!(
            "```cpp\n{}\n```\n\nDefined in `{}:{}`",
            render(name, def),
            definition.path().as_str(),
            definition.start().line()
        );
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range: Some(usage.to_lsp()),
        })
    }
}

/// A macro definition as it would be written.
fn render(name: &str, definition: &Definition) -> String {
    match definition {
        Definition::Function(function) => format!(
            "#define {name}({}) {}",
            function
                .args()
                .iter()
                .map(|t| t.to_source())
                .collect::<Vec<_>>()
                .join(", "),
            body(function.body())
        ),
        Definition::Value(tokens) => format!("#define {name} {}", body(tokens)),
        Definition::Unit | Definition::Void => format!("#define {name}"),
    }
}

/// Body tokens as source; escaped newlines are tokens too, so a multi-line
/// macro reads like it does in the file.
fn body(tokens: &[Arc<Token>]) -> String {
    tokens
        .iter()
        .map(|t| t.to_source())
        .collect::<String>()
        .trim()
        .to_string()
}
