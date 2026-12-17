//! Selection ranges, for expanding a selection outwards step by step: the
//! word, the statement or array element, the inside of the enclosing
//! brackets, the brackets themselves, and so on out to the whole file.

use std::ops::Range;

use tower_lsp::lsp_types::{Position, SelectionRange};
use url::Url;

use crate::{
    files::FileCache,
    lexer::{self, Kind, Language, Token},
    text::{self, LineIndex},
};

pub fn selection_ranges(url: &Url, positions: &[Position]) -> Option<Vec<SelectionRange>> {
    let language = Language::from_url(url)?;
    let text = FileCache::get().text(url)?;
    let tokens = statements(&text, language);
    let index = LineIndex::new(&text);
    Some(
        positions
            .iter()
            .map(|position| {
                let offset = text::offset_at(&text, *position);
                let ranges = expanding(&text, &tokens, offset);
                nest(&ranges, &index).unwrap_or_else(|| SelectionRange {
                    range: index.range(&(offset..offset)),
                    parent: None,
                })
            })
            .collect(),
    )
}

/// The tokens that make up statements: no comments, and no preprocessor
/// directives, which sit outside the code around them.
fn statements(text: &str, language: Language) -> Vec<Token> {
    lexer::code(&lexer::lex(text, language))
        .filter(|t| t.kind != Kind::Directive)
        .cloned()
        .collect()
}

/// Each range must hold the one before it; the innermost comes first.
fn nest(ranges: &[Range<usize>], index: &LineIndex<'_>) -> Option<SelectionRange> {
    let mut selection: Option<SelectionRange> = None;
    for range in ranges.iter().rev() {
        selection = Some(SelectionRange {
            range: index.range(range),
            parent: selection.map(Box::new),
        });
    }
    selection
}

/// The ranges around `offset`, from the innermost out.
fn expanding(text: &str, tokens: &[Token], offset: usize) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut push = |range: Range<usize>| {
        if range.start < range.end
            && ranges.last().is_none_or(|last| {
                range != *last && range.start <= last.start && last.end <= range.end
            })
        {
            ranges.push(range);
        }
    };

    let Some(cursor) = tokens
        .iter()
        .position(|t| t.span.start <= offset && offset <= t.span.end)
        .or_else(|| tokens.iter().position(|t| t.span.start >= offset))
    else {
        push(0..text.len());
        return ranges;
    };
    if tokens[cursor].span.start <= offset {
        if tokens[cursor].kind == Kind::String {
            // the text inside the quotes, then the string
            let span = &tokens[cursor].span;
            push(span.start + 1..span.end.saturating_sub(1).max(span.start + 1));
        }
        push(tokens[cursor].span.clone());
    }

    // the brackets enclosing the cursor, innermost last
    let mut open = Vec::new();
    for (i, token) in tokens.iter().enumerate().take(cursor) {
        match token.kind {
            Kind::Punct('{' | '[' | '(') => open.push(i),
            Kind::Punct('}' | ']' | ')') => {
                open.pop();
            }
            _ => {}
        }
    }
    let mut inner = cursor;
    for &o in open.iter().rev() {
        let close = lexer::matching_close(tokens, o).unwrap_or(tokens.len() - 1);
        if let Some(statement) = statement(tokens, o + 1, close, inner) {
            push(statement);
        }
        if o + 1 < close {
            push(tokens[o + 1].span.start..tokens[close - 1].span.end);
        }
        push(tokens[o].span.start..tokens[close].span.end);
        inner = o;
    }
    if let Some(statement) = statement(tokens, 0, tokens.len(), inner) {
        push(statement);
    }
    push(0..text.len());
    ranges
}

/// The statement or element, between `;`/`,` separators at this level of
/// `tokens[from..to]`, that holds the token at `at`.
fn statement(tokens: &[Token], from: usize, to: usize, at: usize) -> Option<Range<usize>> {
    let mut start = from;
    let mut i = from;
    while i < to {
        let token = &tokens[i];
        match token.kind {
            Kind::Punct('{' | '[' | '(') => {
                // a bracket is part of the statement it's in, whether or
                // not it holds `at`
                i = lexer::matching_close(tokens, i).unwrap_or(to) + 1;
                continue;
            }
            Kind::Punct(';' | ',') => {
                if at < i {
                    break;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let end = i.min(to);
    (start < end).then(|| tokens[start].span.start..tokens[end - 1].span.end)
}

#[cfg(test)]
mod tests {
    use super::{expanding, statements};
    use crate::lexer::Language;

    fn steps(text: &str, at: &str) -> Vec<String> {
        let tokens = statements(text, Language::Sqf);
        let offset = text.find(at).expect("in text") + 1;
        expanding(text, &tokens, offset)
            .into_iter()
            .map(|r| text[r].to_string())
            .collect()
    }

    #[test]
    fn expands_outwards() {
        let text = "_a = 1;\nif (true) then {\n    hint str [_x, \"b\"];\n};";
        assert_eq!(
            steps(text, "_x"),
            vec![
                "_x",
                "_x, \"b\"",
                "[_x, \"b\"]",
                "hint str [_x, \"b\"]",
                "hint str [_x, \"b\"];",
                "{\n    hint str [_x, \"b\"];\n}",
                "if (true) then {\n    hint str [_x, \"b\"];\n}",
                text,
            ]
        );
    }

    #[test]
    fn strings_select_their_inside_first() {
        let text = "hint \"hello world\";";
        assert_eq!(
            steps(text, "ello"),
            vec![
                "hello world",
                "\"hello world\"",
                "hint \"hello world\"",
                text
            ]
        );
    }

    #[test]
    fn directives_are_not_part_of_statements() {
        let text = "#include \"a.hpp\"\nhint \"x\";";
        assert_eq!(steps(text, "int")[1], "hint \"x\"");
    }

    #[test]
    fn empty_and_unbalanced_text() {
        assert_eq!(steps(" x", "x"), vec!["x", " x"]);
        steps("{ [ x", "x");
        steps("x ) ]", "x");
    }
}
