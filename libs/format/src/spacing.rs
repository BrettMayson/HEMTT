//! The spaces between two tokens of a line

use crate::{
    Language, is_close, is_open,
    lexer::{Kind, Token},
};

/// Operators that always have a space on both sides
const SPACED: [&str; 16] = [
    "=", "==", "!=", ">", "<", ">=", "<=", "&&", "||", ">>", "+", "-", "*", "/", "%", "+=",
];

/// If a line is the rest of an expression from the line before it
pub fn continues(previous: Option<&Token>, first: &Token, language: Language) -> bool {
    let Language::Sqf { .. } = language else {
        // What a config has outside of brackets is mostly macros without a `;`
        return false;
    };
    let operator = |token: &Token| SPACED.iter().any(|symbol| token.is(symbol));
    let Some(previous) = previous else {
        return false;
    };
    let ended = previous.is(";") || is_open(previous) || previous.is(",");
    !ended && (operator(first) || operator(previous))
}

/// The space before `next`, `space` is what the file has there
pub fn between(
    before: &[Token],
    space: &str,
    next: &Token,
    language: Language,
    in_value: bool,
) -> String {
    let previous = before.last().expect("there is a token before this one");
    // Comments at the end of lines are often aligned
    if next.kind == Kind::LineComment {
        return if space.is_empty() {
            " ".to_string()
        } else {
            space.to_string()
        };
    }
    let has_space = !space.is_empty();
    let wants = match language {
        Language::Config => config(before, next, in_value),
        Language::Sqf { is_command } => sqf(before, has_space, next, is_command),
    };
    match wants {
        Space::Yes => " ".to_string(),
        Space::No => String::new(),
        Space::AsIs if previous.kind == Kind::BlockComment || next.kind == Kind::BlockComment => {
            space.to_string()
        }
        Space::AsIs => if has_space { " " } else { "" }.to_string(),
        Space::Exact => space.to_string(),
    }
}

/// For each token of a line, if it is a brace of a block in that line that has spaces inside.
///
/// When only one of the two braces has a space, the other one gets it too.
pub fn padded(line: &[Token], language: Language) -> Vec<bool> {
    let mut padded = vec![false; line.len()];
    if matches!(language, Language::Config) {
        // The space could become a part of a value without quotes
        return padded;
    }
    let is_space = |index: usize| line[index].kind == Kind::Space;
    let mut open = Vec::new();
    for (index, token) in line.iter().enumerate() {
        if token.is("{") {
            open.push(index);
        } else if token.is("}")
            && let Some(start) = open.pop()
        {
            let is_empty = line[start + 1..index]
                .iter()
                .all(|token| token.kind == Kind::Space);
            if !is_empty && (is_space(start + 1) || is_space(index - 1)) {
                padded[start] = true;
                padded[index] = true;
            }
        }
    }
    padded
}

enum Space {
    Yes,
    No,
    /// With one space if there are any
    AsIs,
    /// The same as in the file
    Exact,
}

/// What both languages have in common
fn common(previous: &Token, next: &Token) -> Option<Space> {
    if previous.kind == Kind::BlockComment || next.kind == Kind::BlockComment {
        return Some(Space::AsIs);
    }
    if previous.is("{") && next.is("}") {
        return Some(Space::No);
    }
    // `{_x}` and `{ _x }` are both fine, `padded` is for `{_x }`
    if previous.is("{") || next.is("}") {
        return Some(Space::AsIs);
    }
    if next.is(",") || next.is(";") {
        return Some(Space::No);
    }
    if previous.is(",") || previous.is(";") {
        return Some(Space::Yes);
    }
    None
}

/// `in_value` is if the line starts in a value, like an array on several lines
fn config(before: &[Token], next: &Token, in_value: bool) -> Space {
    let previous = &before[before.len() - 1];
    if let Some(space) = common(previous, next) {
        return space;
    }
    let (statement, has_value) = statement(before, in_value);
    if !has_value && is_assign(next) {
        return Space::Yes;
    }
    if is_assign(previous) && !is_value(&before[..before.len() - 1], in_value) {
        return Space::Yes;
    }
    if next.is("{") {
        return if is_open(previous) {
            Space::No
        } else {
            Space::Yes
        };
    }
    if !has_value {
        if statement
            .first()
            .is_some_and(|token| token.kind == Kind::Word && token.text == "class")
        {
            // `class name: parent`
            return if next.is(":") { Space::No } else { Space::Yes };
        }
        if next.is("[") || (previous.is("[") && next.is("]")) {
            return Space::No;
        }
    }
    if is_close(previous) && next.is("}") {
        return Space::AsIs;
    }
    // Values without quotes can be strings, their spaces are part of them
    Space::Exact
}

fn is_assign(token: &Token) -> bool {
    token.is("=") || token.is("+=")
}

/// If what is after this line of a config is in a value
pub fn is_value(line: &[Token], in_value: bool) -> bool {
    statement(line, in_value).1
}

/// The part of a line of a config after the last property or class, and if it has a value
fn statement<'a, 'b>(line: &'b [Token<'a>], in_value: bool) -> (&'b [Token<'a>], bool) {
    let mut start = 0;
    let mut has_value = in_value;
    for (index, token) in line.iter().enumerate() {
        if token.is(";") {
            start = index + 1;
            has_value = false;
        } else if is_assign(token) {
            has_value = true;
        } else if !has_value && (token.is("{") || token.is("}")) {
            start = index + 1;
        }
    }
    (&line[start..], has_value)
}

fn sqf(
    before: &[Token],
    has_space: bool,
    next: &Token,
    is_command: &dyn Fn(&str) -> bool,
) -> Space {
    let previous = &before[before.len() - 1];
    if let Some(space) = common(previous, next) {
        return space;
    }
    if previous.is("(") || previous.is("[") || next.is(")") || next.is("]") {
        return Space::No;
    }
    // `case 1: {`
    if next.is(":") {
        return Space::No;
    }
    if previous.is(":") {
        return Space::Yes;
    }
    if previous.is("!") {
        return Space::No;
    }
    if is_sign(before, has_space, is_command) {
        return Space::No;
    }
    let spaced = |token: &Token| SPACED.iter().any(|symbol| token.is(symbol));
    if spaced(previous) || spaced(next) {
        return Space::Yes;
    }
    if next.is("!") || next.is("{") {
        return Space::Yes;
    }
    let plain = |token: &Token| {
        matches!(token.kind, Kind::Word | Kind::String) || is_open(token) || is_close(token)
    };
    if plain(previous) && plain(next) {
        Space::Yes
    } else {
        // Symbols without a rule, like `#` and `^`
        Space::AsIs
    }
}

/// If the last token is the `-` of a number, and not an operator between two values
fn is_sign(before: &[Token], has_space: bool, is_command: &dyn Fn(&str) -> bool) -> bool {
    let [rest @ .., sign] = before else {
        return false;
    };
    if !(sign.is("-") || sign.is("+")) {
        return false;
    }
    rest.last().is_none_or(|value| match value.kind {
        // `_unit setDir -90`
        Kind::Word => !has_space && is_command(value.text),
        Kind::String => false,
        _ => !is_close(value),
    })
}
