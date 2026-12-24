//! Private (`_name`) variables in one `.sqf` file: where each is written and
//! read, for highlights, references, rename and goto definition.
//!
//! SQF scoping is dynamic, so a private variable can only be followed within
//! its own file. Variable names are case-insensitive, and a variable can be
//! declared by name in a string (`params ["_unit"]`, `private ["_a"]`), so
//! those strings count as occurrences too.

use std::ops::Range;

use tower_lsp::lsp_types::DocumentHighlightKind;

use crate::lexer::{self, Kind, Language, Token};

/// Variables the engine sets, which can't be renamed or declared.
pub const MAGIC: &[&str] = &[
    "_this",
    "_x",
    "_y",
    "_self",
    "_forEachIndex",
    "_exception",
    "_thisScript",
    "_thisFSM",
    "_thisEvent",
    "_thisEventHandler",
    "_thisArgs",
    "_thisId",
    "_time",
    "_fnc_scriptName",
    "_fnc_scriptNameParent",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    /// The byte range of the name itself, without any quotes
    pub span: Range<usize>,
    pub kind: DocumentHighlightKind,
}

#[must_use]
pub fn is_magic(name: &str) -> bool {
    MAGIC.iter().any(|m| m.eq_ignore_ascii_case(name))
}

#[must_use]
pub fn is_private_name(name: &str) -> bool {
    name.len() > 1
        && name.starts_with('_')
        && name.chars().all(crate::text::is_word_char)
        && name.chars().any(|c| c.is_ascii_alphabetic())
}

/// The private variable name at byte `offset`, if the cursor is on one, as a
/// word in code or as a declaring string, with the range of that occurrence.
#[must_use]
pub fn name_at(text: &str, offset: usize) -> Option<(String, Range<usize>)> {
    let tokens = lexer::lex(text, Language::Sqf);
    let token = tokens
        .iter()
        .find(|t| t.span.start <= offset && offset <= t.span.end && !t.is_trivia())?;
    let name = match token.kind {
        Kind::Word => token.text(text),
        Kind::String => string_name(token.text(text))?,
        _ => return None,
    };
    if !is_private_name(name) {
        return None;
    }
    // a string only names a variable where it declares one
    occurrences(text, name)
        .into_iter()
        .find(|o| token.span.start <= o.span.start && o.span.end <= token.span.end)
        .map(|o| (name.to_string(), o.span))
}

/// Every occurrence of the private variable `name` in `text`.
#[must_use]
pub fn occurrences(text: &str, name: &str) -> Vec<Occurrence> {
    let tokens = lexer::lex(text, Language::Sqf)
        .into_iter()
        .filter(|t| !t.is_trivia())
        .collect::<Vec<_>>();
    let mut found = Vec::new();
    // for each open bracket, whether strings in it declare variables
    let mut declaring: Vec<bool> = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Punct('[') => {
                let after_keyword = i > 0
                    && tokens[i - 1].kind == Kind::Word
                    && ["params", "private"]
                        .iter()
                        .any(|k| tokens[i - 1].text(text).eq_ignore_ascii_case(k));
                let inherited = declaring.last().copied().unwrap_or(false);
                declaring.push(after_keyword || inherited);
            }
            Kind::Punct('(' | '{') => declaring.push(false),
            Kind::Punct(']' | ')' | '}') => {
                declaring.pop();
            }
            Kind::Word if token.text(text).eq_ignore_ascii_case(name) => {
                found.push(Occurrence {
                    span: token.span.clone(),
                    kind: if is_assignment(text, &tokens, i) {
                        DocumentHighlightKind::WRITE
                    } else {
                        DocumentHighlightKind::READ
                    },
                });
            }
            Kind::String if declaring.last().copied().unwrap_or(false) => {
                let raw = token.text(text);
                if string_name(raw).is_some_and(|n| n.eq_ignore_ascii_case(name)) {
                    found.push(Occurrence {
                        span: token.span.start + 1..token.span.end - 1,
                        kind: DocumentHighlightKind::WRITE,
                    });
                }
            }
            _ => {}
        }
    }
    found
}

/// Where `name` is first given a value: the first declaration or
/// assignment, or else its first use.
#[must_use]
pub fn definition(text: &str, name: &str) -> Option<Range<usize>> {
    let found = occurrences(text, name);
    found
        .iter()
        .find(|o| o.kind == DocumentHighlightKind::WRITE)
        .or_else(|| found.first())
        .map(|o| o.span.clone())
}

/// The name inside a string that is exactly one private variable name, the
/// way `params` and `private` declare them.
fn string_name(raw: &str) -> Option<&str> {
    let inner = raw.get(1..raw.len().checked_sub(1)?)?;
    is_private_name(inner).then_some(inner)
}

/// `true` when the word at `index` is being assigned: `_x = ...` or
/// `private _x`, but not `_x == ...`.
fn is_assignment(text: &str, tokens: &[Token], index: usize) -> bool {
    let next_is_assign = tokens.get(index + 1).is_some_and(|t| t.is_punct('='))
        && !tokens
            .get(index + 2)
            .is_some_and(|t| t.is_punct('=') && t.span.start == tokens[index + 1].span.end);
    let after_private = index > 0
        && tokens[index - 1].kind == Kind::Word
        && tokens[index - 1].text(text).eq_ignore_ascii_case("private");
    next_is_assign || after_private
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::DocumentHighlightKind;

    use super::{definition, is_private_name, name_at, occurrences};

    const SOURCE: &str = r#"params ["_unit", ["_Count", 0]];
private _total = _unit getVariable "_unit";
// _unit in a comment
if (_TOTAL == _count) then { _total = 1 };
hint "_unit is not a declaration";"#;

    fn texts(name: &str) -> Vec<(&'static str, DocumentHighlightKind)> {
        occurrences(SOURCE, name)
            .into_iter()
            .map(|o| (&SOURCE[o.span], o.kind))
            .collect()
    }

    #[test]
    fn finds_words_and_declaring_strings_case_insensitively() {
        use DocumentHighlightKind as K;
        // `getVariable "_unit"` names a namespace variable, not this one
        assert_eq!(
            texts("_unit"),
            vec![("_unit", K::WRITE), ("_unit", K::READ)]
        );
        assert_eq!(
            texts("_total"),
            vec![
                ("_total", K::WRITE),
                ("_TOTAL", K::READ),
                ("_total", K::WRITE)
            ]
        );
        assert_eq!(
            texts("_count"),
            vec![("_Count", K::WRITE), ("_count", K::READ)]
        );
    }

    #[test]
    fn definition_is_first_write() {
        let span = definition(SOURCE, "_total").expect("defined");
        assert_eq!(&SOURCE[span.clone()], "_total");
        assert_eq!(span.start, SOURCE.find("_total").expect("in source"));
    }

    #[test]
    fn name_at_cursor() {
        let offset = SOURCE.find("_TOTAL").expect("in source") + 2;
        let name = |offset| name_at(SOURCE, offset).map(|(name, _)| name);
        assert_eq!(name(offset).as_deref(), Some("_TOTAL"));
        let offset = SOURCE.find("\"_unit\"").expect("in source") + 3;
        assert_eq!(name(offset).as_deref(), Some("_unit"));
        assert_eq!(name(1), None);
        let comment = SOURCE.find("// _unit").expect("in source") + 4;
        assert_eq!(name(comment), None);
        let get_variable = SOURCE.rfind("\"_unit\"").expect("in source") + 2;
        assert_eq!(name(get_variable), None);
    }

    #[test]
    fn private_names() {
        assert!(is_private_name("_a"));
        assert!(!is_private_name("_"));
        assert!(!is_private_name("__"));
        assert!(!is_private_name("a"));
        assert!(!is_private_name("_a b"));
    }
}
