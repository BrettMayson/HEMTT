//! What calls a function, and which functions it calls.
//!
//! Every use of a function counts, not only `call`, as most are handed to
//! something that calls them later, like `CBA_fnc_addEventHandler`.

use std::ops::Range;

use hemtt_workspace::WorkspacePath;
use tower_lsp::lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyItem, CallHierarchyOutgoingCall, Position,
    Range as LspRange, SymbolKind,
};
use url::Url;

use crate::{
    files::FileCache,
    functions,
    globals::{self, Kind, Project, Target},
    lexer::{self, Language},
    lint,
    text::{self, LineIndex},
    workspace::{EditorWorkspace, EditorWorkspaces},
};

/// The function under the cursor, or else the one the file is for
pub async fn prepare(url: &Url, position: Position) -> Option<Vec<CallHierarchyItem>> {
    Language::from_url(url)?;
    let text = FileCache::get().text(url)?;
    let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
    let source = workspace.join_url(url).ok()?;
    let offset = text::offset_at(&text, position);
    let path = functions::at(&workspace, &source, &text, offset)
        .map(|(path, _)| path)
        .or_else(|| target_of(&source).map(|_| source))?;
    Some(vec![item(&workspace, &path)])
}

pub fn incoming(item: &CallHierarchyItem) -> Option<Vec<CallHierarchyIncomingCall>> {
    let workspace = EditorWorkspaces::get().guess_workspace(&item.uri)?;
    let path = workspace.join_url(&item.uri).ok()?;
    Some(callers(&workspace, &path))
}

pub fn outgoing(item: &CallHierarchyItem) -> Option<Vec<CallHierarchyOutgoingCall>> {
    let workspace = EditorWorkspaces::get().guess_workspace(&item.uri)?;
    let path = workspace.join_url(&item.uri).ok()?;
    let text = FileCache::get()
        .text(&item.uri)
        .or_else(|| path.read_to_string().ok())?;
    Some(callees(&workspace, &path, &text))
}

fn callers(workspace: &EditorWorkspace, path: &WorkspacePath) -> Vec<CallHierarchyIncomingCall> {
    let Some(target) = target_of(path) else {
        return Vec::new();
    };
    globals::files_with(workspace, &Project::of(workspace), &target)
        .into_iter()
        .filter_map(|file| {
            let comments = comments(&file.path, &file.text);
            let index = LineIndex::new(&file.text);
            let from_ranges = file
                .ranges
                .iter()
                .filter(|range| is_use(&file.text, &comments, range))
                .map(|range| index.range(range))
                .collect::<Vec<_>>();
            (!from_ranges.is_empty()).then(|| CallHierarchyIncomingCall {
                from: item(workspace, &file.path),
                from_ranges,
            })
        })
        .collect()
}

fn callees(
    workspace: &EditorWorkspace,
    path: &WorkspacePath,
    text: &str,
) -> Vec<CallHierarchyOutgoingCall> {
    let project = Project::of(workspace);
    let comments = comments(path, text);
    let index = LineIndex::new(text);
    let mut calls: Vec<(Target, Vec<LspRange>)> = Vec::new();
    for (target, range) in globals::find(text, &project.context(lint::addon_name(path))) {
        if target.kind != Kind::Function || !is_use(text, &comments, &range) {
            continue;
        }
        let range = index.range(&range);
        match calls.iter_mut().find(|(known, _)| *known == target) {
            Some((_, ranges)) => ranges.push(range),
            None => calls.push((target, vec![range])),
        }
    }
    calls
        .into_iter()
        .filter_map(|(target, from_ranges)| {
            let file = functions::file(workspace, path, &target.addon, &target.name)?;
            Some(CallHierarchyOutgoingCall {
                to: item(workspace, &file),
                from_ranges,
            })
        })
        .collect()
}

/// The function that is in a file
pub fn target_of(path: &WorkspacePath) -> Option<Target> {
    let file_name = path.filename().to_lowercase();
    let name = file_name.strip_prefix("fnc_")?.strip_suffix(".sqf")?;
    let is_function = path.parent().filename().eq_ignore_ascii_case("functions");
    is_function.then_some(Target::new(Kind::Function, lint::addon_name(path)?, name))
}

/// A function, or a file that isn't one, like `XEH_postInit.sqf` or a config
fn item(workspace: &EditorWorkspace, path: &WorkspacePath) -> CallHierarchyItem {
    let is_function = target_of(path).is_some();
    let file = path.as_str().trim_start_matches('/').to_string();
    CallHierarchyItem {
        name: if is_function {
            functions::name_of(workspace, path)
        } else {
            path.filename()
        },
        kind: if is_function {
            SymbolKind::FUNCTION
        } else {
            SymbolKind::FILE
        },
        tags: None,
        detail: Some(file),
        uri: workspace.to_url(path),
        range: LspRange::default(),
        selection_range: LspRange::default(),
        data: None,
    }
}

pub fn comments(path: &WorkspacePath, text: &str) -> Vec<Range<usize>> {
    let language = Language::from_path(path.as_str()).unwrap_or(Language::Sqf);
    lexer::lex(text, language)
        .into_iter()
        .filter(|token| {
            matches!(
                token.kind,
                lexer::Kind::LineComment | lexer::Kind::BlockComment
            )
        })
        .map(|token| token.span)
        .collect()
}

/// Not the example in a header, and not where the function is made
pub fn is_use(text: &str, comments: &[Range<usize>], range: &Range<usize>) -> bool {
    !text[range.clone()].starts_with("PREP")
        && !text[range.clone()].starts_with("DFUNC")
        && !comments
            .iter()
            .any(|comment| comment.contains(&range.start))
}

#[cfg(test)]
mod tests {
    use hemtt_workspace::WorkspacePath;
    use tower_lsp::lsp_types::SymbolKind;

    use super::{callees, callers, target_of};
    use crate::workspace::{EditorWorkspace, tests::fixture};

    fn path(workspace: &EditorWorkspace, path: &str) -> WorkspacePath {
        workspace.root().join(path).expect("join")
    }

    #[test]
    fn called_by() {
        let workspace = fixture("project");
        let function = path(&workspace, "addons/valid/functions/fnc_doThing.sqf");
        let calls = callers(&workspace, &function);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].from.name, "macros.sqf");
        assert_eq!(calls[0].from.kind, SymbolKind::FILE);
        assert_eq!(
            calls[0].from.detail.as_deref(),
            Some("addons/valid/macros.sqf")
        );
        assert_eq!(calls[0].from_ranges.len(), 2);
        // only functions are called
        let script = path(&workspace, "addons/valid/macros.sqf");
        assert_eq!(callers(&workspace, &script), vec![]);
    }

    #[test]
    fn calls() {
        let workspace = fixture("project");
        let text = "/* Example: [] call FUNC(doThing) */\n\
            [] call FUNC(doThing);\n\
            PREP(doThing); // FUNC(doThing)\n\
            FUNC(missing);\n\
            GVAR(doThing) = QEFUNC(valid,doThing);";
        let calls = callees(
            &workspace,
            &path(&workspace, "addons/valid/macros.sqf"),
            text,
        );
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].to.name, "fix_valid_fnc_doThing");
        assert_eq!(calls[0].to.kind, SymbolKind::FUNCTION);
        let lines = calls[0].from_ranges.iter().map(|range| range.start.line);
        assert_eq!(lines.collect::<Vec<_>>(), vec![1, 4]);
    }

    #[test]
    fn files_of_functions() {
        let workspace = fixture("project");
        let is_function = |file| target_of(&path(&workspace, file)).is_some();
        assert!(is_function("addons/valid/functions/fnc_doThing.sqf"));
        assert!(!is_function("addons/valid/script.sqf"));
    }
}
