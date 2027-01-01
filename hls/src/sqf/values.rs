//! The strings that can be written where one is being typed: the values a
//! command returns, in `combatMode player == "` and in the `case`s of
//! `switch (combatMode player)`, and those a command accepts, in
//! `_group setCombatMode "`.
//!
//! Works on the tokens of the open buffer, as the comparison is still being
//! written.

use std::collections::HashSet;

use arma3_wiki::model::{Call, Param, StringEnumValue, Value};
use hemtt_sqf::parser::database::Database;
use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, CompletionTextEdit, Documentation, MarkupContent,
    MarkupKind, TextEdit,
};

use crate::{
    lexer::{Kind, Token},
    text,
};

/// The values the string at `index` can be: those the command it is
/// compared with can return, when it is the right side of `==`, `!=`,
/// `isEqualTo` or `isNotEqualTo` or a `case` of a `switch`, or those the
/// command it is an argument of accepts.
pub fn completions(
    database: &Database,
    source: &str,
    tokens: &[Token],
    index: usize,
) -> Option<Vec<CompletionItem>> {
    let token = tokens.get(index).filter(|t| t.kind == Kind::String)?;
    let code: Vec<&Token> = tokens[..index].iter().filter(|t| !t.is_trivia()).collect();
    let (detail, values) = comparison(source, &code)
        .and_then(|operator| {
            let (command, values) =
                returned(database, source, left_operand(source, &code[..operator]))?;
            Some((format!("returned by {command}"), values))
        })
        .or_else(|| {
            let (command, values) = returned(database, source, switched(source, &code)?)?;
            Some((format!("returned by {command}"), values))
        })
        .or_else(|| accepted(database, source, &code))?;
    let typed = token
        .text(source)
        .get(1..)
        .unwrap_or_default()
        .split(|c| !text::is_word_char(c))
        .next()
        .unwrap_or_default();
    let start = token.span.start + 1;
    let range = text::range_at(source, &(start..start + typed.len()));
    Some(
        values
            .into_iter()
            .enumerate()
            .map(|(i, value)| CompletionItem {
                label: value.value.clone(),
                kind: Some(CompletionItemKind::ENUM_MEMBER),
                detail: Some(detail.clone()),
                documentation: value.desc.as_ref().map(|desc| {
                    Documentation::MarkupContent(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value: desc.clone(),
                    })
                }),
                // in the order the wiki gives them
                sort_text: Some(format!("{i:04}")),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                    range,
                    new_text: value.value.clone(),
                })),
                ..Default::default()
            })
            .collect(),
    )
}

/// Where the comparison operator before the end of `code` starts.
fn comparison(source: &str, code: &[&Token]) -> Option<usize> {
    let last = code.len().checked_sub(1)?;
    let token = code[last];
    if token.kind == Kind::Word {
        let word = token.text(source);
        return (word.eq_ignore_ascii_case("isEqualTo")
            || word.eq_ignore_ascii_case("isNotEqualTo"))
        .then_some(last);
    }
    let before = last.checked_sub(1)?;
    (token.is_punct('=')
        && (code[before].is_punct('=') || code[before].is_punct('!'))
        && code[before].span.end == token.span.start)
        .then_some(before)
}

/// The end of `code` that is the left side of a comparison: back to what
/// binds less than it, or to the bracket it is in.
fn left_operand<'a, 'b>(source: &str, code: &'b [&'a Token]) -> &'b [&'a Token] {
    let mut depth = 0usize;
    let mut start = code.len();
    while start > 0 {
        let token = code[start - 1];
        match token.kind {
            Kind::Punct(')' | ']' | '}') => depth += 1,
            Kind::Punct('(' | '[' | '{') => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            Kind::Punct(';' | ',' | '=' | '&' | '|' | '<' | '>' | '!') if depth == 0 => break,
            Kind::Word if depth == 0 => {
                let word = token.text(source).to_lowercase();
                if matches!(
                    word.as_str(),
                    "and" | "or" | "then" | "do" | "else" | "exitwith"
                ) {
                    break;
                }
            }
            _ => {}
        }
        start -= 1;
    }
    &code[start..]
}

/// What the `switch` that the `case` at the end of `code` is in switches on.
fn switched<'a, 'b>(source: &str, code: &'b [&'a Token]) -> Option<&'b [&'a Token]> {
    let case = code.len().checked_sub(1)?;
    if !(code[case].kind == Kind::Word && code[case].text(source).eq_ignore_ascii_case("case")) {
        return None;
    }
    // `switch (...) do {`
    let block = opening(code, case)?;
    let is_word = |i: usize, word: &str| {
        code.get(i)
            .is_some_and(|t| t.kind == Kind::Word && t.text(source).eq_ignore_ascii_case(word))
    };
    let close = block.checked_sub(2)?;
    if !is_word(block - 1, "do") || !code[close].is_punct(')') {
        return None;
    }
    let open = opening(code, close)?;
    (open > 0 && is_word(open - 1, "switch")).then(|| &code[open + 1..close])
}

/// The bracket that opens the one `end` is in, or that `end` closes.
fn opening(code: &[&Token], end: usize) -> Option<usize> {
    let mut depth = 0usize;
    for i in (0..end).rev() {
        match code[i].kind {
            Kind::Punct(')' | ']' | '}') => depth += 1,
            Kind::Punct('(' | '[' | '{') => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// The strings the command accepts where the end of `code` is: directly
/// after it, `_group setCombatMode "`, or in an array given to it.
fn accepted<'a>(
    database: &'a Database,
    source: &str,
    code: &[&Token],
) -> Option<(String, Vec<&'a StringEnumValue>)> {
    // the element of each array the string is in, the outermost first
    let mut path = Vec::new();
    let mut end = code.len();
    let word = loop {
        let last = end.checked_sub(1)?;
        let token = code[last];
        if token.kind == Kind::Word {
            break last;
        }
        if !(token.is_punct('[') || token.is_punct(',')) {
            return None;
        }
        let open = if token.is_punct('[') {
            last
        } else {
            opening(code, end)?
        };
        if !code[open].is_punct('[') {
            return None;
        }
        let mut depth = 0usize;
        let mut element = 0;
        for token in &code[open + 1..end] {
            match token.kind {
                Kind::Punct('(' | '[' | '{') => depth += 1,
                Kind::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
                Kind::Punct(',') if depth == 0 => element += 1,
                _ => {}
            }
        }
        path.insert(0, element);
        end = open;
    };
    let command = database.wiki().commands().get(code[word].text(source))?;
    // something before the command is its left argument
    let binary = word > 0
        && matches!(
            code[word - 1].kind,
            Kind::Word | Kind::String | Kind::Punct(')' | ']' | '}')
        );
    let mut seen = HashSet::new();
    let mut values = Vec::new();
    let mut name = "";
    let syntaxes = command
        .syntax()
        .iter()
        .filter(|syntax| match syntax.call() {
            Call::Binary(..) => binary,
            Call::Unary(_) => !binary,
            Call::Nular => false,
        });
    for syntax in syntaxes {
        let item = syntax.right().and_then(|param| element(param, &path));
        let before = values.len();
        if let Some(Param::Item(item)) = item {
            name = item.name();
            strings(item.typ(), &mut |value| {
                if !value.value.is_empty() && seen.insert(value.value.to_lowercase()) {
                    values.push(value);
                }
            });
        }
        // which syntax it is can't be told from the tokens
        if values.len() == before {
            return None;
        }
    }
    (!values.is_empty()).then(|| (format!("`{name}` of {}", command.name()), values))
}

/// The parameter at `path`, the index of the element in each array.
fn element<'a>(param: &'a Param, path: &[usize]) -> Option<&'a Param> {
    let Some((&index, rest)) = path.split_first() else {
        return Some(param);
    };
    match param {
        Param::Item(_) => None,
        Param::Array(params) => match params.get(index)? {
            Param::Infinite(_) => None,
            param => element(param, rest),
        },
        Param::Infinite(params) => match params.as_slice() {
            [param] => element(param, rest),
            _ => None,
        },
    }
}

/// The command whose result `operand` is, with the strings it can return.
fn returned<'a>(
    database: &'a Database,
    source: &str,
    operand: &[&Token],
) -> Option<(&'a str, Vec<&'a StringEnumValue>)> {
    // `(combatMode player)`
    if operand.len() > 2
        && operand[0].is_punct('(')
        && operand[operand.len() - 1].is_punct(')')
        && closing(operand, 0) == Some(operand.len() - 1)
    {
        return returned(database, source, &operand[1..operand.len() - 1]);
    }
    let commands = database.wiki().commands();
    let mut depth = 0usize;
    let mut words = Vec::new();
    for (position, token) in operand.iter().enumerate() {
        match token.kind {
            Kind::Punct('(' | '[' | '{') => depth += 1,
            Kind::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
            Kind::Word if depth == 0 => {
                if let Some(command) = commands.get(token.text(source)) {
                    words.push((position, command));
                }
            }
            _ => {}
        }
    }
    // binary commands bind less than unary ones, and the last is outermost:
    // `_unit getVariable "mode"`, then `combatMode group player`
    let binary = words.iter().rev().find(|(position, command)| {
        *position > 0
            && command
                .syntax()
                .iter()
                .any(|syntax| matches!(syntax.call(), Call::Binary(..)))
    });
    let (position, command) = binary.or_else(|| words.first().filter(|(p, _)| *p == 0))?;
    let used = |call: &Call| match call {
        Call::Binary(..) => *position > 0,
        Call::Unary(_) => *position == 0 && operand.len() > 1,
        Call::Nular => operand.len() == 1,
    };
    let mut seen = HashSet::new();
    let mut values = Vec::new();
    for syntax in command.syntax().iter().filter(|s| used(s.call())) {
        let before = values.len();
        strings(syntax.ret().typ(), &mut |value| {
            // `stance` can return `""`, which can't be picked from a list
            if !value.value.is_empty() && seen.insert(value.value.to_lowercase()) {
                values.push(value);
            }
        });
        // which syntax it is can't be told from the tokens: `name player`
        // isn't `name missionNamespace`
        if values.len() == before {
            return None;
        }
    }
    (!values.is_empty()).then(|| (command.name(), values))
}

/// The bracket that closes the one at `open`.
fn closing(tokens: &[&Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, token) in tokens.iter().enumerate().skip(open) {
        match token.kind {
            Kind::Punct('(' | '[' | '{') => depth += 1,
            Kind::Punct(')' | ']' | '}') => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn strings<'a>(value: &'a Value, found: &mut impl FnMut(&'a StringEnumValue)) {
    match value {
        Value::StringEnum(values) => values.iter().for_each(found),
        Value::OneOf(types) => {
            for typ in types {
                strings(&typ.typ, found);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use hemtt_sqf::parser::database::Database;

    use super::completions;
    use crate::lexer::{Language, lex};

    fn values(source: &str) -> Vec<String> {
        let tokens = lex(source, Language::Sqf);
        completions(&Database::a3(false), source, &tokens, tokens.len() - 1)
            .unwrap_or_default()
            .into_iter()
            .map(|item| item.label)
            .collect()
    }

    #[test]
    fn completes_what_the_command_returns() {
        let modes = ["BLUE", "GREEN", "WHITE", "YELLOW", "RED", "ERROR"];
        assert_eq!(values("if (combatMode player == \""), modes);
        assert_eq!(values("if (combatMode player == \"YEL"), modes);
        assert_eq!(values("(combatMode group player) != '"), modes);
        assert_eq!(values("if ((combatMode _grp) isEqualTo \""), modes);
        assert_eq!(
            values("_ok = alive player && {combatMode _grp isNotEqualTo \""),
            modes
        );
        assert_eq!(values("if (_a && combatMode _grp == \""), modes);
        assert_eq!(
            values("stance player != \"CR"),
            ["STAND", "CROUCH", "PRONE", "UNDEFINED"]
        );
    }

    #[test]
    fn completes_the_cases_of_a_switch() {
        let modes = ["BLUE", "GREEN", "WHITE", "YELLOW", "RED", "ERROR"];
        assert_eq!(values("switch (combatMode _grp) do {\n    case \""), modes);
        assert_eq!(
            values("switch (combatMode _grp) do { case \"RED\": { hint 'x'; }; case \""),
            modes
        );
        let none: [&str; 0] = [];
        assert_eq!(values("switch (_mode) do { case \""), none);
        assert_eq!(
            values("switch (combatMode _grp) do { case \"RED\": { hint \""),
            none
        );
    }

    #[test]
    fn completes_arguments() {
        let modes = ["BLUE", "GREEN", "WHITE", "YELLOW", "RED"];
        assert_eq!(values("_grp setCombatMode \""), modes);
        assert_eq!(values("(group player) setCombatMode \"YE"), modes);
        assert!(
            values("player disableAI \"")
                .iter()
                .any(|value| value == "MOVE")
        );
        // in an array
        assert!(
            values("player createDiaryRecord [\"Diary\", [\"Title\", \"Text\"], taskNull, \"")
                .iter()
                .any(|value| value == "SUCCEEDED")
        );
        let none: [&str; 0] = [];
        assert_eq!(values("player createDiaryRecord [\""), none);
        assert_eq!(values("hint \""), none);
        assert_eq!(values("_grp setCombatMode [\""), none);
    }

    #[test]
    fn only_after_a_comparison_with_a_command() {
        let none: [&str; 0] = [];
        assert_eq!(values("hint \""), none);
        assert_eq!(values("_mode == \""), none);
        assert_eq!(values("combatMode player + \""), none);
        assert_eq!(values("_unit getVariable \"mode\" == \""), none);
        assert_eq!(values("[combatMode player] == \""), none);
        assert_eq!(values("combatMode player = \""), none);
        // only one of its syntaxes returns names
        assert_eq!(values("name player == \""), none);
    }
}
