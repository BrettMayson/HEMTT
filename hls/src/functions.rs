//! Functions that follow the CBA/ACE layout, where the function
//! `{prefix}_{addon}_fnc_{name}` lives in `addons/{addon}/functions/fnc_{name}.sqf`
//! and is referenced in code as `FUNC(name)` or `EFUNC(addon,name)`.

use std::ops::Range;

use hemtt_workspace::WorkspacePath;
use tower_lsp::lsp_types::{Location, Range as LspRange, SymbolInformation, SymbolKind};

use crate::{
    files::FileCache,
    globals,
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

/// The full name of the function in the file `path`, as [`file`] finds it.
pub fn name_of(workspace: &EditorWorkspace, path: &WorkspacePath) -> String {
    let file_name = path.filename();
    let file_name = file_name.trim_end_matches(".sqf");
    let Some(addon) = lint::addon_name(path) else {
        return file_name.to_string();
    };
    let name = file_name
        .get(.."fnc_".len())
        .filter(|start| start.eq_ignore_ascii_case("fnc_"))
        .map_or(file_name, |start| &file_name[start.len()..]);
    let config = workspace.config();
    full_name(config.as_ref().map(|c| c.prefix()), addon, name)
}

/// The function file for `addon` and `name`, next to `from` (in `addons/`
/// or `optionals/`, whichever `from` is in), if it exists. Names are matched
/// ignoring case, as the game does.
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
    let file_name = format!("fnc_{name}.sqf");
    folders.into_iter().find_map(|folder| {
        let root = workspace.root_disk().join(folder);
        let addon_dir = child_ignoring_case(&root, addon)?;
        let functions = child_ignoring_case(&root.join(&addon_dir), "functions")?;
        let file = child_ignoring_case(&root.join(&addon_dir).join(&functions), &file_name)?;
        workspace
            .root()
            .join(format!("/{folder}/{addon_dir}/{functions}/{file}"))
            .ok()
    })
}

/// The name of the entry of `dir` called `name`, ignoring case.
fn child_ignoring_case(dir: &std::path::Path, name: &str) -> Option<String> {
    fs_err::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .find(|entry| entry.eq_ignore_ascii_case(name))
}

/// The function referenced at byte `offset` of `text`, in any of the ways
/// [`globals`] knows, if its file exists, with the range of the reference.
pub fn at(
    workspace: &EditorWorkspace,
    source: &WorkspacePath,
    text: &str,
    offset: usize,
) -> Option<(WorkspacePath, Range<usize>)> {
    let project = globals::Project::of(workspace);
    let (target, range) = globals::at(text, offset, &project.context(lint::addon_name(source)))?;
    if target.kind != globals::Kind::Function {
        return None;
    }
    file(workspace, source, &target.addon, &target.name).map(|path| (path, range))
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
    use super::{all, at, header_of, is_subsequence, name_of, workspace_symbols};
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
            assert_eq!(name_of(&workspace, &path), "fix_valid_fnc_doThing");
        }
        assert!(at(&workspace, &source, "FUNC(missing)", 6).is_none());
        // the game ignores case, so a differently cased name still resolves
        assert!(at(&workspace, &source, "FUNC(DOTHING)", 6).is_some());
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
