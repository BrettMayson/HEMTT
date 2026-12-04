//! Functions that follow the CBA/ACE layout, where the function
//! `{prefix}_{addon}_fnc_{name}` lives in `addons/{addon}/functions/fnc_{name}.sqf`
//! and is referenced in code as `FUNC(name)` or `EFUNC(addon,name)`.

use std::{ops::Range, sync::LazyLock};

use hemtt_workspace::WorkspacePath;
use regex::Regex;
use tower_lsp::lsp_types::{Location, Range as LspRange, SymbolInformation, SymbolKind};

use crate::{
    files::FileCache,
    lexer::{self, Kind, Language},
    lint,
    workspace::EditorWorkspace,
};

/// A function's file in the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    /// `{prefix}_{addon}_fnc_{name}`, as it is called at runtime
    pub full_name: String,
    pub addon: String,
    pub name: String,
    pub path: WorkspacePath,
}

/// Every function file in the workspace's addons.
pub fn all(workspace: &EditorWorkspace) -> Vec<Function> {
    let prefix = workspace.config().map(|c| c.prefix().to_string());
    let mut functions = Vec::new();
    for folder in ["addons", "optionals"] {
        let Ok(addons) = fs_err::read_dir(workspace.root_disk().join(folder)) else {
            continue;
        };
        for addon in addons.flatten() {
            let addon_name = addon.file_name().to_string_lossy().to_string();
            let Ok(files) = fs_err::read_dir(addon.path().join("functions")) else {
                continue;
            };
            for file in files.flatten() {
                let file_name = file.file_name().to_string_lossy().to_string();
                let Some(name) = file_name
                    .strip_prefix("fnc_")
                    .and_then(|n| n.strip_suffix(".sqf"))
                else {
                    continue;
                };
                let Ok(path) = workspace
                    .root()
                    .join(format!("{folder}/{addon_name}/functions/{file_name}"))
                else {
                    continue;
                };
                functions.push(Function {
                    full_name: full_name(prefix.as_deref(), &addon_name, name),
                    addon: addon_name.clone(),
                    name: name.to_string(),
                    path,
                });
            }
        }
    }
    functions.sort_by(|a, b| a.full_name.cmp(&b.full_name));
    functions
}

fn full_name(prefix: Option<&str>, addon: &str, name: &str) -> String {
    prefix.map_or_else(
        || format!("{addon}_fnc_{name}"),
        |prefix| format!("{prefix}_{addon}_fnc_{name}"),
    )
}

/// The function file for `addon` and `name`, next to `from` (in `addons/`
/// or `optionals/`, whichever `from` is in), if it exists.
pub fn file(
    workspace: &EditorWorkspace,
    from: &WorkspacePath,
    addon: &str,
    name: &str,
) -> Option<WorkspacePath> {
    if addon.is_empty() || name.is_empty() {
        return None;
    }
    let folder = from.as_str().split('/').nth(1).unwrap_or("addons");
    let mut folders = vec![folder, "addons", "optionals"];
    folders.dedup();
    folders.into_iter().find_map(|folder| {
        let path = workspace
            .root()
            .join(format!("/{folder}/{addon}/functions/fnc_{name}.sqf"))
            .ok()?;
        path.exists().unwrap_or(false).then_some(path)
    })
}

/// The function referenced at byte `offset` of `text`, written as
/// `FUNC(name)`, `EFUNC(addon,name)`, their `Q` variants, or the full
/// `prefix_addon_fnc_name`, with the range of the reference.
pub fn at(
    workspace: &EditorWorkspace,
    source: &WorkspacePath,
    text: &str,
    offset: usize,
) -> Option<(WorkspacePath, Range<usize>)> {
    static CALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(Q?E?FUNC)\(\s*(\w+)\s*(?:,\s*(\w+)\s*)?\)").expect("valid regex")
    });
    static GLOBAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(\w+?)_(\w+?)_fnc_(\w+)\b").expect("valid regex"));

    let line_start = text[..offset.min(text.len())]
        .rfind('\n')
        .map_or(0, |i| i + 1);
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |i| line_start + i);
    let line = &text[line_start..line_end];
    let column = offset - line_start;
    let current_addon = lint::addon_name(source).unwrap_or_default();

    for caps in CALL.captures_iter(line) {
        let whole = caps.get(0).expect("group 0 always matches");
        if !(whole.start() <= column && column <= whole.end()) {
            continue;
        }
        let first = caps.get(2).map_or("", |m| m.as_str());
        let second = caps.get(3).map(|m| m.as_str());
        let (addon, name) = if caps[1].contains('E') {
            (first, second?)
        } else {
            (current_addon, first)
        };
        let range = line_start + whole.start()..line_start + whole.end();
        return file(workspace, source, addon, name).map(|path| (path, range));
    }
    let prefix = workspace.config().map(|c| c.prefix().to_string());
    for caps in GLOBAL.captures_iter(line) {
        let whole = caps.get(0).expect("group 0 always matches");
        if !(whole.start() <= column && column <= whole.end()) {
            continue;
        }
        // `prefix_addon` can't be split on `_` reliably when either part
        // holds one, so the project prefix is matched first
        let full = whole.as_str();
        let (addon, name) = full.split_once("_fnc_")?;
        let addon = match &prefix {
            Some(prefix) => addon.strip_prefix(&format!("{prefix}_"))?,
            None => addon.split_once('_')?.1,
        };
        let range = line_start + whole.start()..line_start + whole.end();
        return file(workspace, source, addon, name).map(|path| (path, range));
    }
    None
}

/// The leading block comment of a function file, the header that describes
/// its arguments and return value, without its comment markers.
pub fn header(workspace: &EditorWorkspace, path: &WorkspacePath) -> Option<String> {
    let url = workspace.to_url(path);
    let text = FileCache::get()
        .text(&url)
        .or_else(|| path.read_to_string().ok())?;
    header_of(&text)
}

fn header_of(text: &str) -> Option<String> {
    let token = lexer::lex(text, Language::Sqf)
        .into_iter()
        .find(|t| t.kind != Kind::Directive && t.kind != Kind::LineComment)?;
    if token.kind != Kind::BlockComment {
        return None;
    }
    let body = token
        .text(text)
        .trim_start_matches("/*")
        .trim_end_matches("*/");
    let lines = body
        .lines()
        .map(|line| {
            let line = line.trim();
            line.strip_prefix('*')
                .map_or(line, |rest| rest.strip_prefix(' ').unwrap_or(rest))
        })
        .collect::<Vec<_>>();
    let header = lines.join("\n").trim().to_string();
    (!header.is_empty()).then_some(header)
}

/// Functions across every workspace matching `query`, for workspace symbol
/// search. The query matches a function when its characters appear in the
/// full name in order, ignoring case, so `acefncdam` finds
/// `ace_medical_fnc_addDamage`.
#[allow(deprecated)] // `SymbolInformation::deprecated` has no builder, must be named
pub fn workspace_symbols(workspaces: &[EditorWorkspace], query: &str) -> Vec<SymbolInformation> {
    let query = query.to_lowercase();
    let mut symbols = Vec::new();
    for workspace in workspaces {
        for function in all(workspace) {
            if !is_subsequence(&query, &function.full_name.to_lowercase()) {
                continue;
            }
            symbols.push(SymbolInformation {
                name: function.full_name,
                kind: SymbolKind::FUNCTION,
                tags: None,
                deprecated: None,
                location: Location {
                    uri: workspace.to_url(&function.path),
                    range: LspRange::default(),
                },
                container_name: Some(function.addon),
            });
        }
    }
    symbols
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut haystack = haystack.chars();
    needle.chars().all(|c| haystack.any(|h| h == c))
}

#[cfg(test)]
mod tests {
    use super::{all, at, header_of, is_subsequence, workspace_symbols};
    use crate::workspace::tests::fixture;

    #[test]
    fn lists_functions_with_full_names() {
        let functions = all(&fixture("project"));
        let names: Vec<_> = functions.iter().map(|f| f.full_name.as_str()).collect();
        assert_eq!(names, vec!["fix_valid_fnc_doThing"]);
    }

    #[test]
    fn resolves_func_efunc_and_full_name() {
        let workspace = fixture("project");
        let source = workspace
            .root()
            .join("addons/valid/script.sqf")
            .expect("join");
        for text in [
            "[] call FUNC(doThing);",
            "[] call EFUNC(valid,doThing);",
            "[] call fix_valid_fnc_doThing;",
            "QFUNC(doThing)",
        ] {
            let offset = text.find("doThing").expect("in text");
            let (path, range) = at(&workspace, &source, text, offset)
                .unwrap_or_else(|| panic!("{text} should resolve"));
            assert!(path.as_str().ends_with("functions/fnc_doThing.sqf"));
            assert!(text[range].contains("doThing"));
        }
        assert!(at(&workspace, &source, "FUNC(missing)", 6).is_none());
        assert!(at(&workspace, &source, "hint 'a'", 2).is_none());
    }

    #[test]
    fn workspace_symbols_match_subsequences() {
        assert!(is_subsequence("acefncdam", "ace_medical_fnc_adddamage"));
        assert!(is_subsequence("", "anything"));
        assert!(!is_subsequence("zz", "ace_fnc_z"));
        let found = workspace_symbols(&[fixture("project")], "dothing");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].container_name.as_deref(), Some("valid"));
        assert_eq!(
            workspace_symbols(&[fixture("project")], "nothing_here"),
            vec![]
        );
    }

    #[test]
    fn header_strips_comment_markers() {
        let text = "#include \"x.hpp\"\n/*\n * Author: A\n * Does it.\n */\nparams [];";
        assert_eq!(header_of(text).as_deref(), Some("Author: A\nDoes it."));
        assert_eq!(header_of("params [];\n/* late */"), None);
    }
}
