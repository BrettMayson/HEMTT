//! Replacing code with what a diagnostic suggests

use std::ops::Range;

use super::{Diagnostic, WorkspaceFiles};
use crate::WorkspacePath;

/// How a suggestion can be used
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Applicability {
    /// It does the same as the code it replaces, and can be applied without looking at it
    Always,
    /// It can replace the code, but might not be what is meant, or not do exactly the same
    #[default]
    Maybe,
    /// It shows what to write, and can't replace the code
    Example,
}

/// Code to replace, and what to replace it with
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub file: WorkspacePath,
    /// In bytes. Can be more than what is labelled
    pub range: Range<usize>,
    pub original: String,
    pub replacement: String,
    pub applicability: Applicability,
}

impl Fix {
    #[must_use]
    /// The fix for a diagnostic, if its suggestion can replace the code it is for
    pub fn of(diagnostic: &Diagnostic, files: &WorkspaceFiles) -> Option<Self> {
        if diagnostic.applicability == Applicability::Example {
            return None;
        }
        let [replacement] = diagnostic.suggestions.as_slice() else {
            return None;
        };
        // Other labels, such as where a value is used, are context
        let mut primary = diagnostic.labels.iter().filter(|label| label.is_primary());
        let label = primary.next()?;
        if primary.next().is_some() {
            return None;
        }
        let source = files.content(label.file());
        let range = with_brackets(&source, label.range().clone())?;
        let original = source.get(range.clone())?.to_string();
        if original.is_empty() || original == *replacement {
            return None;
        }
        Some(Self {
            file: label.file().clone(),
            range,
            original,
            replacement: replacement.clone(),
            applicability: diagnostic.applicability,
        })
    }
}

/// Labels often start or end just inside of a bracket, like `if (a) then {b} else {c`.
/// Grow the range to have both of every pair, `None` if there is something else in between.
fn with_brackets(source: &str, range: Range<usize>) -> Option<Range<usize>> {
    let mut open = Vec::new();
    let mut unopened = Vec::new();
    let mut quote = None;
    for c in source.get(range.clone())?.chars() {
        match (quote, c) {
            (Some(q), _) => {
                if q == c {
                    quote = None;
                }
            }
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => open.push(c),
            (None, ')' | ']' | '}') => match open.pop() {
                Some(bracket) if closing(bracket) == c => {}
                Some(_) => return None,
                None => unopened.push(c),
            },
            _ => {}
        }
    }
    if quote.is_some() {
        return None;
    }
    let Range { mut start, mut end } = range;
    while let Some(bracket) = open.pop() {
        let rest = &source[end..];
        let trimmed = rest.trim_start();
        if !trimmed.starts_with(closing(bracket)) {
            return None;
        }
        end += rest.len() - trimmed.len() + 1;
    }
    for bracket in unopened {
        let before = source[..start].trim_end();
        if before.chars().next_back().map(closing) != Some(bracket) {
            return None;
        }
        start = before.len() - 1;
    }
    Some(start..end)
}

const fn closing(bracket: char) -> char {
    match bracket {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => '\0',
    }
}

#[cfg(test)]
mod tests {
    use super::with_brackets;

    /// The range is marked with `<` and `>`
    fn grown(marked: &str) -> Option<String> {
        let start = marked.find('<').expect("a start");
        let end = marked.find('>').expect("an end") - 1;
        let source = marked.replace(['<', '>'], "");
        with_brackets(&source, start..end).map(|range| source[range].to_string())
    }

    #[test]
    fn ranges_include_both_brackets() {
        for (marked, expected) in [
            ("a = <b>;", "b"),
            (
                "a = <if (b) then {c} else {d> };",
                "if (b) then {c} else {d }",
            ),
            ("if ({<alive _x} count b> > 0)", "{alive _x} count b"),
            ("(<1 - (a % 1)) + a>;", "(1 - (a % 1)) + a"),
            ("a + <(typeOf (b # 6>))", "(typeOf (b # 6))"),
            ("<a == ')'>", "a == ')'"),
            ("<(a \"(\">)", "(a \"(\")"),
        ] {
            assert_eq!(grown(marked).as_deref(), Some(expected), "{marked}");
        }
    }

    #[test]
    fn something_else_before_the_bracket() {
        assert_eq!(grown("<(a> + b)"), None);
        assert_eq!(grown("(a + <b)>"), None);
        assert_eq!(grown("<(a]>"), None);
        assert_eq!(grown("<\"a> b\""), None);
    }
}
