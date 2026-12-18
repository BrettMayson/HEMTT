//! Clickable paths: `#include`s, absolute `\prefix\...` paths in strings, and
//! the `PATHTOF`/`PATHTOEF` family of macros.

use std::{ops::Range, sync::LazyLock};

use hemtt_workspace::WorkspacePath;
use regex::Regex;
use tower_lsp::lsp_types::DocumentLink;
use url::Url;

use crate::{
    files::FileCache,
    lexer::{self, Kind, Language},
    lint,
    text::LineIndex,
    workspace::EditorWorkspaces,
};

pub async fn document_links(url: &Url) -> Option<Vec<DocumentLink>> {
    let language = Language::from_url(url)?;
    let text = FileCache::get().text(url)?;
    let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
    let source = workspace.join_url(url).ok()?;
    let index = LineIndex::new(&text);
    Some(
        find(&text, language, &source)
            .into_iter()
            .map(|(span, path)| DocumentLink {
                range: index.range(&span),
                target: Some(workspace.to_url(&path)),
                tooltip: Some(path.as_str().to_string()),
                data: None,
            })
            .collect(),
    )
}

/// Each path in `text` that resolves to a file, with the span it was
/// written at.
fn find(
    text: &str,
    language: Language,
    source: &WorkspacePath,
) -> Vec<(Range<usize>, WorkspacePath)> {
    static PATH_MACRO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\bQ?PATHTO(E?)F(?:_SYS)?\(\s*(?:(\w+)\s*,\s*)?([^,()\s]+)\s*\)")
            .expect("valid regex")
    });

    let mut links = Vec::new();
    for token in lexer::lex(text, language) {
        match token.kind {
            Kind::Directive => {
                let raw = token.text(text);
                let Some(("include", args)) = lexer::directive(raw) else {
                    continue;
                };
                let path = args.trim_matches(|c| c == '"' || c == '<' || c == '>');
                if path.is_empty() {
                    continue;
                }
                let Some(offset) = raw.find(path) else {
                    continue;
                };
                if let Some(found) = locate(source, path) {
                    let start = token.span.start + offset;
                    links.push((start..start + path.len(), found));
                }
            }
            Kind::String => {
                let inner = token.span.start + 1..token.span.end.saturating_sub(1);
                let Some(path) = text.get(inner.clone()) else {
                    continue;
                };
                // only absolute paths: a bare `"name.sqf"` is often not a path
                if path.starts_with('\\')
                    && path.contains('.')
                    && !path.contains(char::is_whitespace)
                    && let Some(found) = locate(source, path)
                {
                    links.push((inner, found));
                }
            }
            _ => {}
        }
    }
    for caps in PATH_MACRO.captures_iter(text) {
        let path = caps.get(3).expect("group 3 always matches");
        let addon = if caps[1].is_empty() {
            lint::addon_name(source).map(str::to_string)
        } else {
            caps.get(2).map(|m| m.as_str().to_string())
        };
        let Some(addon) = addon else {
            continue;
        };
        let folder = source.as_str().split('/').nth(1).unwrap_or("addons");
        let relative = path.as_str().replace('\\', "/");
        let found = locate(source, &format!("/{folder}/{addon}/{relative}"))
            .or_else(|| locate(source, &format!("/addons/{addon}/{relative}")));
        if let Some(found) = found {
            links.push((path.range(), found));
        }
    }
    links.sort_by_key(|(span, _)| span.start);
    links
}

fn locate(source: &WorkspacePath, path: &str) -> Option<WorkspacePath> {
    let found = source.locate(path).ok()??;
    found.path.is_file().unwrap_or(false).then_some(found.path)
}

#[cfg(test)]
mod tests {
    use super::find;
    use crate::{lexer::Language, workspace::tests::fixture};

    #[test]
    fn links_includes_prefixed_paths_and_path_macros() {
        let workspace = fixture("project");
        let source = workspace
            .root()
            .join("addons/valid/functions/fnc_doThing.sqf")
            .expect("join");
        let text = concat!(
            "#include \"..\\script_component.hpp\"\n",
            "#include \"missing.hpp\"\n",
            "x = \"\\z\\fix\\addons\\valid\\script.sqf\";\n",
            "y = QPATHTOF(functions\\fnc_doThing.sqf);\n",
            "z = QPATHTOEF(valid,script.sqf);\n",
            "w = \"not a path\";\n",
        );
        let links: Vec<_> = find(text, Language::Sqf, &source)
            .into_iter()
            .map(|(span, path)| (&text[span], path.as_str().to_string()))
            .collect();
        assert_eq!(
            links,
            vec![
                (
                    "..\\script_component.hpp",
                    "/addons/valid/script_component.hpp".to_string()
                ),
                (
                    "\\z\\fix\\addons\\valid\\script.sqf",
                    "/addons/valid/script.sqf".to_string()
                ),
                (
                    "functions\\fnc_doThing.sqf",
                    "/addons/valid/functions/fnc_doThing.sqf".to_string()
                ),
                ("script.sqf", "/addons/valid/script.sqf".to_string()),
            ]
        );
    }
}
