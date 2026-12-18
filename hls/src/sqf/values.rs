//! The values a string can be compared with: in `combatMode player == "`,
//! the combat modes that `combatMode` returns.
//!
//! Works on the tokens of the open buffer, as the comparison is still being
//! written.

use std::collections::HashSet;

use arma3_wiki::model::{Call, StringEnumValue, Value};
use hemtt_sqf::parser::database::Database;
use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, CompletionTextEdit, Documentation, MarkupContent,
    MarkupKind, TextEdit,
};

use crate::{
    lexer::{Kind, Token},
    text,
};

/// The values the command compared with the string at `index` can return,
/// when that string is the right side of `==`, `!=`, `isEqualTo` or
/// `isNotEqualTo`.
pub fn completions(
    database: &Database,
    source: &str,
    tokens: &[Token],
    index: usize,
) -> Option<Vec<CompletionItem>> {
    let token = tokens.get(index).filter(|t| t.kind == Kind::String)?;
    let code: Vec<&Token> = tokens[..index].iter().filter(|t| !t.is_trivia()).collect();
    let operand = &code[..comparison(source, &code)?];
    let (command, values) = returned(database, source, left_operand(source, operand))?;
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
                detail: Some(format!("returned by {command}")),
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
