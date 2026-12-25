use std::collections::{BTreeSet, HashSet};

use hemtt_sqf::parser::database::Database;
use hemtt_workspace::{WorkspacePath, reporting::Definition};
use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, CompletionResponse, Documentation, MarkupContent,
    MarkupKind, TextDocumentPositionParams,
};

use crate::{
    config::{ConfigAnalyzer, properties},
    files::FileCache,
    functions,
    lexer::{self, Kind, Language},
    lint,
    preprocessor::PreprocessorAnalyzer,
    sqf::{SqfAnalyzer, events, hover::function_usage, values},
    stringtables, text,
    workspace::{EditorWorkspace, EditorWorkspaces},
};

const WIKI: &str = "https://community.bistudio.com/wiki/";

pub async fn completion(position: TextDocumentPositionParams) -> Option<CompletionResponse> {
    let url = &position.text_document.uri;
    let language = Language::from_url(url)?;
    let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
    let source = workspace.join_url(url).ok()?;
    let text = FileCache::get().text(url)?;
    let offset = text::offset_at(&text, position.position);
    let line = text::line_before(&text, offset);

    let tokens = lexer::lex(&text, language);
    let trivia = tokens
        .iter()
        .position(|t| is_inside_trivia(t, &text, offset));

    if let Some(items) = macro_argument(&workspace, &source, line) {
        return Some(CompletionResponse::Array(items));
    }
    if let Some(strings) = stringtables::key_completions(&workspace, line, position.position).await
    {
        return Some(strings);
    }
    if let Some(index) = trivia {
        // nothing else to suggest while writing a string or a comment
        if language != Language::Sqf {
            return None;
        }
        let database = SqfAnalyzer::get().get_database(&workspace).ok()?;
        return events::name_completions(&database, &text, &tokens, index)
            .or_else(|| values::completions(&database, &text, &tokens, index))
            .map(CompletionResponse::Array);
    }
    let word = current_word(line);
    if word.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    let before = lexer::lex(&text[..offset], language);
    if language == Language::Config {
        if let Ok(database) = SqfAnalyzer::get().get_database(&workspace) {
            items = properties::completions(&database, &text[..offset], &before);
        }
    } else if word.starts_with('_') {
        let scope_text = &text[..offset];
        items = private_variable_completions(scope_text, &word);
    } else {
        if let Ok(database) = SqfAnalyzer::get().get_database(&workspace) {
            if "params".starts_with(&word.to_lowercase()) {
                items.extend(events::params_completions(
                    &database,
                    &text[..offset],
                    &before,
                ));
            }
            items.extend(command_completions(&database, &word));
            items.extend(wiki_function_completions(&database, &word));
        }
        // the project's own files say more than what the wiki has for them
        let project = function_completions(&workspace, &word);
        items.retain(|item| {
            !project
                .iter()
                .any(|f| f.label.eq_ignore_ascii_case(&item.label))
        });
        items.extend(project);
    }
    if word.starts_with(|c: char| c.is_ascii_uppercase()) {
        items.extend(macro_completions(&source, &word));
    }
    (!items.is_empty()).then_some(CompletionResponse::Array(items))
}

/// `true` when `offset` is inside a string or comment, including at the end
/// of a line comment or of a string whose closing quote isn't typed yet.
fn is_inside_trivia(token: &lexer::Token, text: &str, offset: usize) -> bool {
    let open_ended = match token.kind {
        Kind::LineComment => true,
        Kind::String => {
            let raw = token.text(text);
            raw.len() < 2 || !raw.ends_with(&raw[..1])
        }
        Kind::BlockComment => !token.text(text).ends_with("*/"),
        _ => return false,
    };
    token.span.start < offset
        && (offset < token.span.end || (open_ended && offset == token.span.end))
}

/// Completions for an argument of a `FUNC`/`EFUNC`/`PATHTOF`/... macro call
/// the cursor is inside.
fn macro_argument(
    workspace: &EditorWorkspace,
    source: &WorkspacePath,
    line: &str,
) -> Option<Vec<CompletionItem>> {
    let (name, name_end) = crate::preprocessor::find_name(line);
    let args = line.get(name_end + 1..)?;
    if args.contains(['(', ')']) {
        return None;
    }
    let args = args.split(',').map(str::trim).collect::<Vec<_>>();
    let current = args.len() - 1;
    let folder = source.as_str().split('/').nth(1).unwrap_or("addons");
    let addon = lint::addon_name(source);
    let functions = |addon: &str| {
        named(
            get_functions_defined(workspace, addon),
            CompletionItemKind::FUNCTION,
        )
    };
    let addons = || named(get_addons(workspace), CompletionItemKind::MODULE);
    Some(match (name, current) {
        ("FUNC" | "QFUNC", 0) => functions(addon?),
        (
            "EFUNC" | "QEFUNC" | "PATHTOEF" | "QPATHTOEF" | "ELSTRING" | "LELSTRING" | "ECSTRING",
            0,
        ) => addons(),
        ("EFUNC" | "QEFUNC", 1) => functions(args[0]),
        ("LSTRING" | "LLSTRING" | "CSTRING", 0) => {
            stringtables::name_completions(workspace, addon?)
        }
        ("ELSTRING" | "LELSTRING" | "ECSTRING", 1) => {
            stringtables::name_completions(workspace, args[0])
        }
        ("PATHTOF" | "QPATHTOF", 0) => path(workspace, folder, addon?, args[0]),
        ("PATHTOEF" | "QPATHTOEF", 1) => path(workspace, folder, args[0], args[1]),
        _ => return None,
    })
    .filter(|items| !items.is_empty())
}

fn named(names: Vec<String>, kind: CompletionItemKind) -> Vec<CompletionItem> {
    names
        .into_iter()
        .map(|label| CompletionItem {
            label,
            kind: Some(kind),
            ..Default::default()
        })
        .collect()
}

/// Private (`_var`) variables visible at the end of `text_before_cursor`:
/// used earlier in the file and not inside an already-closed `{...}` block,
/// matching `prefix`. Strings and comments don't count, but a variable
/// declared by name in a string, as `params` does, does.
fn private_variable_completions(text_before_cursor: &str, prefix: &str) -> Vec<CompletionItem> {
    let prefix = prefix.to_lowercase();
    let mut scopes: Vec<Vec<&str>> = vec![Vec::new()];
    for token in lexer::lex(text_before_cursor, Language::Sqf) {
        match token.kind {
            Kind::Punct('{') => scopes.push(Vec::new()),
            Kind::Punct('}') => {
                if scopes.len() > 1 {
                    scopes.pop();
                }
            }
            // the word being typed is not a suggestion for itself
            Kind::Word if token.span.end == text_before_cursor.len() => {}
            Kind::Word => scopes
                .last_mut()
                .expect("never empty")
                .push(token.text(text_before_cursor)),
            Kind::String => {
                let raw = token.text(text_before_cursor);
                if let Some(inner) = raw.get(1..raw.len().saturating_sub(1)) {
                    scopes.last_mut().expect("never empty").push(inner);
                }
            }
            _ => {}
        }
    }
    let mut seen = HashSet::new();
    let mut items: Vec<CompletionItem> = scopes
        .into_iter()
        .flatten()
        .filter(|name| crate::sqf::is_private_name(name))
        .filter(|name| name.to_lowercase().starts_with(&prefix))
        .filter(|name| seen.insert(name.to_lowercase()))
        .map(|name| CompletionItem {
            label: name.to_string(),
            kind: Some(CompletionItemKind::VARIABLE),
            ..Default::default()
        })
        .collect();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items
}

/// The identifier characters immediately before the cursor
fn current_word(text_at_cursor: &str) -> String {
    text_at_cursor
        .chars()
        .rev()
        .take_while(|c| text::is_word_char(*c))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// Commands with a dedicated snippet in `languages/sqf.snippets.json`, so they
/// aren't suggested twice (once as the snippet, once as a plain keyword).
const SNIPPET_COMMANDS: &[&str] = &[
    "if",
    "while",
    "for",
    "foreach",
    "switch",
    "try",
    "waituntil",
    "params",
    "private",
];

/// Commands never suggested, such as misspelt aliases, compared lowercase.
const NO_SUGGEST_COMMANDS: &[&str] = &["setdammage"];

/// Arma 3 commands (including any project-defined custom commands) matching `prefix`
fn command_completions(database: &Database, prefix: &str) -> Vec<CompletionItem> {
    let prefix = prefix.to_lowercase();
    let mut items: Vec<CompletionItem> = database
        .wiki()
        .commands()
        .raw()
        .values()
        .filter(|command| command.name().to_lowercase().starts_with(&prefix))
        .filter(|command| !SNIPPET_COMMANDS.contains(&command.name().to_lowercase().as_str()))
        .filter(|command| !NO_SUGGEST_COMMANDS.contains(&command.name().to_lowercase().as_str()))
        .map(|command| {
            let is_flow = command.groups().iter().any(|g| g == "Program Flow");
            CompletionItem {
                label: command.name().to_string(),
                kind: Some(if is_flow {
                    CompletionItemKind::KEYWORD
                } else {
                    CompletionItemKind::FUNCTION
                }),
                detail: Some("Arma 3 Command".to_string()),
                documentation: Some(Documentation::MarkupContent(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: format!(
                        "[BI Wiki]({WIKI}{})\n\n{}",
                        command.name().replace(' ', "_"),
                        command.description()
                    ),
                })),
                ..Default::default()
            }
        })
        .collect();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items
}

/// The project's functions by their full name, once the word being typed
/// could be one.
fn function_completions(workspace: &EditorWorkspace, prefix: &str) -> Vec<CompletionItem> {
    if prefix.len() < 3 {
        return Vec::new();
    }
    let prefix = prefix.to_lowercase();
    functions::all(workspace)
        .into_iter()
        .filter(|f| f.full_name.to_lowercase().starts_with(&prefix))
        .map(|f| {
            let header = functions::header(workspace, &f.path);
            CompletionItem {
                label: f.full_name,
                kind: Some(CompletionItemKind::FUNCTION),
                detail: Some(f.path.as_str().to_string()),
                documentation: header.map(|header| {
                    Documentation::MarkupContent(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value: format!("```text\n{header}\n```"),
                    })
                }),
                ..Default::default()
            }
        })
        .collect()
}

/// Functions of the game and of common mods, once the word being typed could
/// be one. Those a mod marks as internal are left out.
fn wiki_function_completions(database: &Database, prefix: &str) -> Vec<CompletionItem> {
    if prefix.len() < 3 {
        return Vec::new();
    }
    let prefix = prefix.to_lowercase();
    let mut items: Vec<CompletionItem> = database
        .wiki()
        .functions()
        .iter()
        .filter(|(_, f)| f.public() && f.name().to_lowercase().starts_with(&prefix))
        .map(|(package, function)| CompletionItem {
            label: function.name().to_string(),
            kind: Some(CompletionItemKind::FUNCTION),
            detail: Some(format!("{package} function")),
            documentation: Some(Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                // the rest is in the hover, there can be hundreds of these
                value: function.syntax().first().map_or_else(
                    || function.description().to_string(),
                    |syntax| {
                        format!(
                            "```sqf\n{}\n```\n\n{}",
                            function_usage(function, syntax.call()),
                            function.description()
                        )
                    },
                ),
            })),
            ..Default::default()
        })
        .collect();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items
}

/// Macros in scope for `source`, from its last preprocessing.
fn macro_completions(source: &WorkspacePath, prefix: &str) -> Vec<CompletionItem> {
    let analyzer = PreprocessorAnalyzer::get();
    let Some(entry) = analyzer.for_source(source) else {
        return Vec::new();
    };
    let prefix = prefix.to_lowercase();
    let mut items = entry
        .cache
        .macros
        .iter()
        .filter(|(name, _)| name.to_lowercase().starts_with(&prefix))
        .filter_map(|(name, defs)| {
            let (_, def) = defs.last()?;
            let detail = match def {
                Definition::Function(f) => format!(
                    "{name}({})",
                    f.args()
                        .iter()
                        .map(std::string::ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                _ => "macro".to_string(),
            };
            Some(CompletionItem {
                label: name.clone(),
                kind: Some(if def.is_function() {
                    CompletionItemKind::FUNCTION
                } else {
                    CompletionItemKind::CONSTANT
                }),
                detail: Some(detail),
                ..Default::default()
            })
        })
        .collect::<Vec<_>>();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items
}

/// The short names (`name` in `fnc_name`) of the functions in `addon`, from
/// its function files and from what the last checks found it defines.
fn get_functions_defined(workspace: &EditorWorkspace, addon: &str) -> Vec<String> {
    let mut items = BTreeSet::new();
    for function in functions::all(workspace) {
        if function.addon.eq_ignore_ascii_case(addon) {
            items.insert(function.name);
        }
    }
    let recorded = |name: &str| {
        name.rsplit_once("_fnc_")
            .map_or(name, |(_, short)| short)
            .to_string()
    };
    if let Some(config) = ConfigAnalyzer::get().functions_defined.get(addon) {
        for funcs in config.values() {
            items.extend(funcs.iter().map(|(_, f)| recorded(f)));
        }
    }
    if let Some(sqf) = SqfAnalyzer::get().functions_defined.get(addon) {
        for funcs in sqf.values() {
            items.extend(funcs.iter().map(|(_, f)| recorded(f)));
        }
    }
    items.into_iter().collect()
}

/// Every addon in the workspace.
fn get_addons(workspace: &EditorWorkspace) -> Vec<String> {
    let mut addons = BTreeSet::new();
    for folder in ["addons", "optionals"] {
        if let Ok(entries) = fs_err::read_dir(workspace.root_disk().join(folder)) {
            addons.extend(
                entries
                    .flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().to_string()),
            );
        }
    }
    addons.into_iter().collect()
}

/// The files and folders in the folder of the partial path `typed`, relative
/// to an addon.
fn path(
    workspace: &EditorWorkspace,
    folder: &str,
    addon: &str,
    typed: &str,
) -> Vec<CompletionItem> {
    let typed = typed.replace('\\', "/");
    let dir = typed.rsplit_once('/').map_or("", |(dir, _)| dir);
    let list_path = format!("/{folder}/{addon}/{dir}");
    let list_path = list_path.trim_end_matches('/');
    let Ok(path) = workspace.root().join(list_path) else {
        return Vec::new();
    };
    let Ok(entries) = path.read_dir() else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for item in entries {
        let kind = if item.is_file().unwrap_or(false) {
            CompletionItemKind::FILE
        } else if item.is_dir().unwrap_or(false) {
            CompletionItemKind::FOLDER
        } else {
            continue;
        };
        items.push(CompletionItem {
            label: item.filename(),
            kind: Some(kind),
            ..Default::default()
        });
    }
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::CompletionItem;

    use super::{
        command_completions, current_word, get_addons, get_functions_defined, macro_argument, path,
        private_variable_completions, wiki_function_completions,
    };
    use crate::sqf::SqfAnalyzer;
    use crate::workspace::tests::fixture;

    #[test]
    fn lists_addon_files() {
        let items = path(&fixture("project"), "addons", "valid", "");
        assert!(items.iter().any(|i| i.label == "script.sqf"), "{items:?}");
    }

    /// A half-typed `#include` path names a directory that does not exist.
    #[test]
    fn missing_directory_is_empty() {
        let empty = [] as [CompletionItem; 0];
        assert_eq!(path(&fixture("project"), "addons", "valid", "nope/"), empty);
        assert_eq!(
            path(&fixture("project"), "addons", "nosuchaddon", ""),
            empty
        );
    }

    #[test]
    fn current_word_takes_trailing_identifier() {
        assert_eq!(current_word("hint \"test\"; cutRs"), "cutRs");
        assert_eq!(current_word("if (hi"), "hi");
        assert_eq!(current_word(""), "");
        assert_eq!(current_word("hint ("), "");
    }

    #[test]
    fn command_completions_matches_prefix_case_insensitively() {
        let database = SqfAnalyzer::get()
            .get_database(&fixture("plain"))
            .expect("builds");
        let items = command_completions(&database, "hint");
        assert!(items.iter().any(|i| i.label == "hint"), "{items:?}");

        let items = command_completions(&database, "HIN");
        assert!(items.iter().any(|i| i.label == "hint"), "{items:?}");
    }

    #[test]
    fn wiki_functions_are_suggested() {
        let database = SqfAnalyzer::get()
            .get_database(&fixture("plain"))
            .expect("builds");
        let items = wiki_function_completions(&database, "cba_fnc_localE");
        assert_eq!(labels(&items), vec!["CBA_fnc_localEvent"]);
        let empty = [] as [CompletionItem; 0];
        assert_eq!(wiki_function_completions(&database, "cb"), empty);
        // `Public: No`
        assert_eq!(
            wiki_function_completions(&database, "ace_common_fnc_addActionEventHandler"),
            empty
        );
    }

    #[test]
    fn command_completions_excludes_snippet_commands() {
        let database = SqfAnalyzer::get()
            .get_database(&fixture("plain"))
            .expect("builds");
        let items = command_completions(&database, "if");
        assert!(!items.iter().any(|i| i.label == "if"), "{items:?}");

        let items = command_completions(&database, "wait");
        assert!(!items.iter().any(|i| i.label == "waitUntil"), "{items:?}");

        let items = command_completions(&database, "setDam");
        assert_eq!(labels(&items), vec!["setDamage"]);
    }

    #[test]
    fn private_variable_completions_finds_used_vars_once() {
        let text = "private _unit = objNull;\n_unitGroup = group _unit;";
        let items = private_variable_completions(text, "_uni");
        let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, vec!["_unit", "_unitGroup"]);
    }

    #[test]
    fn private_variable_completions_ignores_bare_underscores() {
        let empty = [] as [CompletionItem; 0];
        assert_eq!(private_variable_completions("_", "_"), empty);
        assert_eq!(private_variable_completions("__", "_"), empty);
    }

    #[test]
    fn private_variable_completions_ignores_mid_identifier_underscores() {
        let text = "[unit] call ace_advanced_throwing_fnc_canThrow;";
        let items = private_variable_completions(text, "_");
        assert!(items.is_empty(), "{items:?}");
    }

    fn labels(items: &[CompletionItem]) -> Vec<&str> {
        items.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn closed_sibling_scopes_are_not_visible() {
        let text = "private _outer = 1;\nif (true) then {\n  private _inner = 2;\n};\n_";
        assert_eq!(
            labels(&private_variable_completions(text, "_")),
            vec!["_outer"]
        );
    }

    #[test]
    fn open_ancestor_scopes_are_visible() {
        // the outer block never closes in this prefix, so it's still in scope
        let text =
            "{\n  private _outer = 1;\n  if (true) then {\n    private _inner = 2;\n  };\n  _";
        assert_eq!(
            labels(&private_variable_completions(text, "_")),
            vec!["_outer"]
        );
    }

    /// Braces and names in strings and comments used to be read as code.
    #[test]
    fn strings_and_comments_are_not_code() {
        let text = "params [\"_unit\"];\nhint \"{\";\n// _commented\nprivate _after = 1;\n_";
        assert_eq!(
            labels(&private_variable_completions(text, "_")),
            vec!["_after", "_unit"]
        );
    }

    #[test]
    fn word_being_typed_is_not_suggested() {
        let text = "private _unit = 1;\n_un";
        assert_eq!(
            labels(&private_variable_completions(text, "_un")),
            vec!["_unit"]
        );
    }

    #[test]
    fn strings_and_comments_suppress_completion() {
        use super::is_inside_trivia;
        use crate::lexer::{Language, lex};
        let inside = |text: &str| {
            lex(text, Language::Sqf)
                .iter()
                .any(|t| is_inside_trivia(t, text, text.len()))
        };
        assert!(inside("hint \"abc"));
        assert!(inside("x // abc"));
        assert!(inside("/* abc"));
        assert!(!inside("hint \"abc\""));
        assert!(!inside("/* abc */"));
        assert!(!inside("hint"));
    }

    #[test]
    fn macro_arguments() {
        let workspace = fixture("project");
        let source = workspace
            .root()
            .join("addons/valid/script.sqf")
            .expect("join");
        let complete = |line: &str| {
            macro_argument(&workspace, &source, line)
                .map(|items| items.into_iter().map(|i| i.label).collect::<Vec<_>>())
        };
        assert_eq!(
            complete("[] call FUNC(do").as_deref(),
            Some(&["doThing".to_string()][..])
        );
        assert_eq!(
            complete("[] call EFUNC(").as_deref(),
            Some(&["noprefix".to_string(), "valid".to_string()][..])
        );
        assert_eq!(
            complete("[] call EFUNC(valid, d").as_deref(),
            Some(&["doThing".to_string()][..])
        );
        assert_eq!(
            complete("QPATHTOF(functions\\").as_deref(),
            Some(&["fnc_doThing.sqf".to_string()][..])
        );
        assert_eq!(
            complete("hint LLSTRING(").as_deref(),
            Some(&["Farewell".to_string(), "Greeting".to_string()][..])
        );
        assert_eq!(
            complete("hint LELSTRING(valid,G").as_deref(),
            Some(&["Farewell".to_string(), "Greeting".to_string()][..])
        );
        assert_eq!(complete("hint (str 1"), None);
        assert_eq!(complete("[] call FUNC(a) + (1"), None);
    }

    #[test]
    fn addons_and_functions_from_files() {
        let workspace = fixture("project");
        assert_eq!(get_addons(&workspace), vec!["noprefix", "valid"]);
        assert_eq!(get_functions_defined(&workspace, "valid"), vec!["doThing"]);
    }

    #[test]
    fn private_variable_completions_ignores_forward_references() {
        // only the text before the cursor is given
        let text = "_a = 1;\n_b = 2;";
        assert_eq!(
            labels(&private_variable_completions(text, "_")),
            vec!["_a", "_b"]
        );
    }
}
