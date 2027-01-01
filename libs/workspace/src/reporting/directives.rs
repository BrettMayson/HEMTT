//! What the directives of the preprocessor did
//!
//! The output of the preprocessor doesn't have the directives anymore. This is what they were, so
//! that it is still known which code is only there because of an `#ifdef`, and what was left out.

use std::{ops::Range, sync::Arc};

use crate::WorkspacePath;

use super::Token;

#[derive(Clone, Debug, Default)]
/// The directives of a file, and of the files it includes
pub struct Directives {
    /// The name of every directive, like `ifdef`
    pub all: Vec<Arc<Token>>,
    /// Every `#if`, `#ifdef` and `#ifndef`, but not the ones in code that was left out
    pub conditionals: Vec<Conditional>,
    /// Lints that are suppressed by a `#pragma`
    pub suppressions: Vec<Suppression>,
    /// Variables from `#pragma hemtt ignore_variables`
    pub ignored_variables: Vec<String>,
    /// The preprocessor was able to check the file, but it should not be rapified
    pub no_rapify: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
/// One side of a [`Conditional`]
pub struct BranchId {
    /// Index of the conditional
    pub conditional: usize,
    /// Index of the branch in the conditional
    pub branch: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Where a branch starts or ends in the output
pub enum BranchEdge {
    Start(BranchId),
    End(BranchId),
}

#[derive(Clone, Debug)]
/// An `#if`, `#ifdef` or `#ifndef`, up to the `#endif`
pub struct Conditional {
    /// The code after the condition, and the code after `#else`
    pub branches: Vec<Branch>,
}

#[derive(Clone, Debug)]
/// The code between two directives of a [`Conditional`]
pub struct Branch {
    /// The `if`, `ifdef`, `ifndef` or `else` that starts it
    pub directive: Arc<Token>,
    /// If the code is in the output, only one branch of a conditional is
    pub active: bool,
    /// Where the code is in the file, in bytes. `None` if it doesn't end in the same file
    pub body: Option<Range<usize>>,
    /// Where the code is in the output, in characters. Empty if it was left out
    pub output: Range<usize>,
}

#[derive(Clone, Debug)]
/// A part of a file where a lint is suppressed
pub struct Suppression {
    /// `sqf` or `config`, as in `lints.toml`
    pub group: String,
    /// The name of the lint
    pub lint: String,
    /// The lint in the `#pragma`
    pub token: Arc<Token>,
    pub file: WorkspacePath,
    /// In bytes, `None` is until the end of the file
    pub range: (usize, Option<usize>),
}

impl Suppression {
    #[must_use]
    /// If the lint is suppressed at an offset in a file
    pub fn covers(&self, group: &str, lint: &str, file: &WorkspacePath, offset: usize) -> bool {
        self.group == group
            && self.lint == lint
            && offset >= self.range.0
            && self.range.1.is_none_or(|end| offset < end)
            && self.file == *file
    }
}

#[must_use]
/// The code without its comments
pub fn without_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    let mut quote = None;
    while let Some(c) = rest.chars().next() {
        if quote.is_none() {
            let end = if rest.starts_with("//") {
                Some(rest.find('\n').unwrap_or(rest.len()))
            } else if rest.starts_with("/*") {
                Some(rest.find("*/").map_or(rest.len(), |end| end + 2))
            } else {
                None
            };
            if let Some(end) = end {
                out.push(' ');
                rest = &rest[end..];
                continue;
            }
        }
        if c == '"' || c == '\'' {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(c);
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::without_comments;

    #[test]
    fn comments_are_not_code() {
        assert_eq!(
            without_comments("a /* b */ c // d\n\"// e\" 'f\"/*' g"),
            "a   c  \n\"// e\" 'f\"/*' g"
        );
    }
}
