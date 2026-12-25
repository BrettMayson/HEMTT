//! The names of a function's parameters, shown in front of the arguments of
//! the calls to it: `[`_unit: `player, `_damage: `1] call FUNC(hit)`.

use std::{collections::HashMap, ops::Range};

use arma3_wiki::model::{Function, Param};
use hemtt_sqf::parser::database::Database;
use hemtt_workspace::WorkspacePath;
use tower_lsp::lsp_types::{InlayHint, InlayHintKind, InlayHintLabel, Range as LspRange};
use url::Url;

use crate::{
    files::FileCache,
    functions,
    globals::{self, Kind as NameKind, Project},
    lexer::{self, Kind, Language, Token},
    lint,
    text::{self, LineIndex},
    workspace::{EditorWorkspace, EditorWorkspaces},
};

use super::SqfAnalyzer;

/// The name of each parameter, none for one that is skipped with `""`
type Names = Vec<Option<String>>;

impl SqfAnalyzer {
    pub async fn inlay_hints(&self, url: &Url, range: LspRange) -> Option<Vec<InlayHint>> {
        if Language::from_url(url)? != Language::Sqf {
            return None;
        }
        let text = FileCache::get().text(url)?;
        let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
        let source = workspace.join_url(url).ok()?;
        let database = self.get_database(&workspace).ok()?;
        let range = text::offset_at(&text, range.start)..text::offset_at(&text, range.end);
        let index = LineIndex::new(&text);
        Some(
            hints(&workspace, &source, &database, &text, &range)
                .into_iter()
                .map(|(offset, name)| InlayHint {
                    position: index.position(offset),
                    label: InlayHintLabel::String(format!("{name}:")),
                    kind: Some(InlayHintKind::PARAMETER),
                    text_edits: None,
                    tooltip: None,
                    padding_left: None,
                    padding_right: Some(true),
                    data: None,
                })
                .collect(),
        )
    }
}

/// The name to show in front of the arguments in `range`
fn hints(
    workspace: &EditorWorkspace,
    source: &WorkspacePath,
    database: &Database,
    text: &str,
    range: &Range<usize>,
) -> Vec<(usize, String)> {
    let project = Project::of(workspace);
    let targets = globals::find(text, &project.context(lint::addon_name(source)))
        .into_iter()
        .filter(|(target, _)| target.kind == NameKind::Function)
        .map(|(target, range)| (range.start, target))
        .collect::<HashMap<_, _>>();
    let tokens = code(text);
    let mut known: HashMap<String, Option<Names>> = HashMap::new();
    let mut hints = Vec::new();
    for at in 1..tokens.len() {
        let word = tokens[at].text(text);
        if !(word.eq_ignore_ascii_case("call") || word.eq_ignore_ascii_case("spawn")) {
            continue;
        }
        let Some(function) = tokens.get(at + 1) else {
            continue;
        };
        let Some(open) = opening(&tokens, at - 1) else {
            continue;
        };
        if tokens[at].span.end < range.start || tokens[open].span.start > range.end {
            continue;
        }
        let target = targets.get(&function.span.start);
        let key = target.map_or_else(
            || function.text(text).to_lowercase(),
            |target| format!("{}_fnc_{}", target.addon, target.name),
        );
        let names = known.entry(key).or_insert_with(|| {
            target.map_or_else(
                || params_in_wiki(database.wiki().functions().find(function.text(text))?.1),
                |target| {
                    let file = functions::file(workspace, source, &target.addon, &target.name)?;
                    let text = FileCache::get()
                        .text(&workspace.to_url(&file))
                        .or_else(|| file.read_to_string().ok())?;
                    params_of(&text)
                },
            )
        });
        let Some(names) = names else {
            continue;
        };
        for (argument, name) in elements(&tokens[open..at]).into_iter().zip(names) {
            if let Some(name) = name
                && let Some(first) = argument.first()
                && range.contains(&first.span.start)
                && !says_the_same(text, argument, name)
            {
                hints.push((first.span.start, name.clone()));
            }
        }
    }
    hints.sort();
    hints
}

/// Everything but comments and directives
fn code(text: &str) -> Vec<Token> {
    lexer::lex(text, Language::Sqf)
        .into_iter()
        .filter(|token| !token.is_trivia() && token.kind != Kind::Directive)
        .collect()
}

/// The `[` of the array that ends at `close`, if that is the end of one
fn opening(tokens: &[Token], close: usize) -> Option<usize> {
    if !tokens[close].is_punct(']') {
        return None;
    }
    let mut depth = 0_usize;
    for (index, token) in tokens[..=close].iter().enumerate().rev() {
        match token.kind {
            Kind::Punct(']' | ')' | '}') => depth += 1,
            Kind::Punct('[' | '(' | '{') => {
                depth -= 1;
                if depth == 0 {
                    return token.is_punct('[').then_some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// The elements of an array, from its `[` to its `]`
fn elements(array: &[Token]) -> Vec<&[Token]> {
    let inside = &array[1..array.len() - 1];
    let mut elements = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    for (index, token) in inside.iter().enumerate() {
        match token.kind {
            Kind::Punct('[' | '(' | '{') => depth += 1,
            Kind::Punct(']' | ')' | '}') => depth = depth.saturating_sub(1),
            Kind::Punct(',') if depth == 0 => {
                elements.push(&inside[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    if !inside.is_empty() {
        elements.push(&inside[start..]);
    }
    elements
}

/// The names in the `params` of a function, the one for its own arguments
fn params_of(text: &str) -> Option<Names> {
    let tokens = code(text);
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Punct('[' | '(' | '{') => depth += 1,
            Kind::Punct(']' | ')' | '}') => depth = depth.saturating_sub(1),
            Kind::Word if depth == 0 && token.text(text).eq_ignore_ascii_case("params") => {
                // `_value params [...]` splits something else
                let own = index.checked_sub(1).is_none_or(|before| {
                    let before = &tokens[before];
                    before.is_punct(';')
                        || before.is_punct('}')
                        || before.is_punct(')')
                        || before.text(text).eq_ignore_ascii_case("_this")
                });
                if !own || !tokens.get(index + 1)?.is_punct('[') {
                    continue;
                }
                let array = &tokens[index + 1..];
                let close = closing(array)?;
                let names = elements(&array[..=close])
                    .into_iter()
                    .map(|element| {
                        element
                            .iter()
                            .find(|token| !token.is_punct('['))
                            .filter(|token| token.kind == Kind::String)
                            .map(|token| token.text(text).trim_matches(['"', '\'']).to_string())
                            .filter(|name| !name.is_empty())
                    })
                    .collect();
                return Some(names);
            }
            _ => {}
        }
    }
    None
}

/// The `]` of the array `tokens` starts with
fn closing(tokens: &[Token]) -> Option<usize> {
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Punct('[' | '(' | '{') => depth += 1,
            Kind::Punct(']' | ')' | '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// The names on the wiki, when there is only one way to call the function
fn params_in_wiki(function: &Function) -> Option<Names> {
    let [syntax] = function.syntax() else {
        return None;
    };
    let Some(Param::Array(params)) = syntax.right() else {
        return None;
    };
    Some(
        params
            .iter()
            .map(|param| match param {
                Param::Item(item) => says_something(&item.name).then(|| item.name.clone()),
                Param::Array(_) | Param::Infinite(_) => None,
            })
            .collect(),
    )
}

/// Many pages on the wiki only have `param1`, `param2`
fn says_something(name: &str) -> bool {
    let word = name.trim_end_matches(|c: char| c.is_ascii_digit());
    !["", "arg", "argument", "param", "parameter"]
        .iter()
        .any(|generic| word.eq_ignore_ascii_case(generic))
}

/// `_unit` and `GVAR(unit)` don't need to be told to be the `_unit`
fn says_the_same(text: &str, argument: &[Token], name: &str) -> bool {
    let plain = |name: &str| name.trim_start_matches('_').to_lowercase();
    let word = match argument {
        [word] => word,
        [_, open, word, close] if open.is_punct('(') && close.is_punct(')') => word,
        _ => return false,
    };
    word.kind == Kind::Word && plain(word.text(text)) == plain(name)
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use hemtt_sqf::parser::database::Database;

    use super::{hints, params_of};
    use crate::workspace::tests::fixture;

    static DATABASE: LazyLock<Database> = LazyLock::new(|| Database::a3(false));

    /// The text with the hints written into it
    fn shown(text: &str) -> String {
        let workspace = fixture("project");
        let source = workspace
            .root()
            .join("addons/valid/macros.sqf")
            .expect("join");
        let mut shown = text.to_string();
        let all = 0..text.len();
        for (offset, name) in hints(&workspace, &source, &DATABASE, text, &all)
            .into_iter()
            .rev()
        {
            shown.insert_str(offset, &format!("<{name}>"));
        }
        shown
    }

    #[test]
    fn calls() {
        assert_eq!(
            shown("[player] call FUNC(doThing);"),
            "[<_unit>player] call FUNC(doThing);"
        );
        assert_eq!(
            shown("[[a, b] select 0, 2] spawn fix_valid_fnc_doThing;"),
            "[<_unit>[a, b] select 0, 2] spawn fix_valid_fnc_doThing;"
        );
        assert_eq!(
            shown("[[player] call FUNC(doThing)] call FUNC(doThing);"),
            "[<_unit>[<_unit>player] call FUNC(doThing)] call FUNC(doThing);"
        );
    }

    #[test]
    fn nothing_to_say() {
        for text in [
            "[_unit] call FUNC(doThing);",
            "[GVAR(unit)] call FUNC(doThing);",
            "[] call FUNC(doThing);",
            "player call FUNC(doThing);",
            "(_a select [0, 1]) call FUNC(doThing);",
            "[player] call FUNC(missing);",
            "// [player] call FUNC(doThing);",
            "[player] call",
            "] call FUNC(doThing);",
        ] {
            assert_eq!(shown(text), text);
        }
    }

    #[test]
    fn from_the_wiki() {
        assert_eq!(
            shown("[a, 0, 50] call BIS_fnc_findSafePos;"),
            "[<center>a, <minDist>0, <maxDist>50] call BIS_fnc_findSafePos;"
        );
        // `param1` and `param2`
        let text = "[a, b] call BIS_fnc_distance2D;";
        assert_eq!(shown(text), text);
    }

    #[test]
    fn params() {
        let names = |text| {
            let names = params_of(text)?;
            let names = names.iter().map(|name| name.as_deref().unwrap_or("-"));
            Some(names.collect::<Vec<_>>().join(" "))
        };
        assert_eq!(
            names(
                "#include \"a.hpp\"\n/* params [\"_no\"] */ params [\"_a\", '', [\"_b\", [], [[]]], X];"
            ),
            Some("_a - _b -".to_string())
        );
        assert_eq!(
            names("{ params [\"_x\"] } count a; _a params [\"_x\"]; _this params [\"_b\"];"),
            Some("_b".to_string())
        );
        assert_eq!(names("private _a = _this select 0;"), None);
    }
}
