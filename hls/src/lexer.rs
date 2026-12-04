//! A forgiving lexer for raw, unpreprocessed SQF and config source.
//!
//! The editor features that work on one open buffer (folding, outline,
//! highlights, rename, links) need to know what is code and what is a
//! comment, a string or a preprocessor directive, but must keep working while
//! the file is half typed and doesn't preprocess or parse. This lexer never
//! fails: anything it doesn't recognise becomes a [`Kind::Punct`].

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `[A-Za-z0-9_]+`, numbers included
    Word,
    /// `"..."`, or `'...'` in SQF, quotes included
    String,
    /// `// ...` to the end of the line
    LineComment,
    /// `/* ... */`
    BlockComment,
    /// `#...` at the start of a line, with its `\` continuations
    Directive,
    /// Any other single non-whitespace character
    Punct(char),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub span: Range<usize>,
}

impl Token {
    #[must_use]
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.span.clone()]
    }

    #[must_use]
    pub const fn is_punct(&self, c: char) -> bool {
        matches!(self.kind, Kind::Punct(p) if p == c)
    }

    #[must_use]
    pub const fn is_trivia(&self) -> bool {
        matches!(self.kind, Kind::LineComment | Kind::BlockComment)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Sqf,
    Config,
}

impl Language {
    /// The language of a file, from its extension.
    #[must_use]
    pub fn from_path(path: &str) -> Option<Self> {
        let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
        match ext.as_str() {
            "sqf" | "sqm" | "fsm" => Some(Self::Sqf),
            "cpp" | "hpp" | "h" | "ext" | "inc" | "rvmat" | "bisurf" | "cfg" => Some(Self::Config),
            _ => None,
        }
    }

    #[must_use]
    pub fn from_url(url: &url::Url) -> Option<Self> {
        Self::from_path(url.path())
    }
}

#[must_use]
pub fn lex(source: &str, language: Language) -> Vec<Token> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < bytes.len() {
        let b = bytes[i];
        let start = i;
        let kind = match b {
            b'\n' => {
                line_start = true;
                i += 1;
                continue;
            }
            b' ' | b'\t' | b'\r' => {
                i += 1;
                continue;
            }
            b'#' if line_start => {
                // a directive runs to the end of the line, and onto the next
                // while the line ends in `\`
                loop {
                    let Some(nl) = bytes[i..].iter().position(|&b| b == b'\n') else {
                        i = bytes.len();
                        break;
                    };
                    let line_end = i + nl;
                    let continued = source[i..line_end].trim_end().ends_with('\\');
                    i = line_end;
                    if !continued {
                        break;
                    }
                    i += 1;
                }
                Kind::Directive
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i = bytes[i..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(bytes.len(), |nl| i + nl);
                Kind::LineComment
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = source[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| i + 2 + end + 2);
                Kind::BlockComment
            }
            b'"' => {
                i = string_end(bytes, i, b'"');
                Kind::String
            }
            b'\'' if language == Language::Sqf => {
                i = string_end(bytes, i, b'\'');
                Kind::String
            }
            b if b.is_ascii_alphanumeric() || b == b'_' => {
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                Kind::Word
            }
            _ => {
                let c = source[i..].chars().next().unwrap_or_default();
                i += c.len_utf8();
                Kind::Punct(c)
            }
        };
        line_start = false;
        tokens.push(Token {
            kind,
            span: start..i,
        });
    }
    tokens
}

/// The end of a string opened at `start`; a doubled quote is an escaped
/// quote, not the end. An unterminated string runs to the end of the line, so
/// a quote being typed doesn't swallow the rest of the file.
fn string_end(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == quote {
            if bytes.get(i + 1) == Some(&quote) {
                i += 2;
                continue;
            }
            return i + 1;
        }
        if bytes[i] == b'\n' {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

/// The tokens that are code: no comments.
pub fn code(tokens: &[Token]) -> impl Iterator<Item = &Token> {
    tokens.iter().filter(|t| !t.is_trivia())
}

/// The index of the token that closes the bracket opened at `open`, counting
/// only brackets of the same kind.
#[must_use]
pub fn matching_close(tokens: &[Token], open: usize) -> Option<usize> {
    let Kind::Punct(open_char) = tokens.get(open)?.kind else {
        return None;
    };
    let close_char = match open_char {
        '{' => '}',
        '[' => ']',
        '(' => ')',
        _ => return None,
    };
    let mut depth = 0usize;
    for (i, token) in tokens.iter().enumerate().skip(open) {
        if token.is_punct(open_char) {
            depth += 1;
        } else if token.is_punct(close_char) {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The name and arguments of a `#define`/`#include`/... directive.
#[must_use]
pub fn directive(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix('#')?.trim_start();
    let name_end = rest
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    Some((&rest[..name_end], rest[name_end..].trim()))
}

#[cfg(test)]
mod tests {
    use super::{Kind, Language, directive, lex, matching_close};

    fn kinds(source: &str, language: Language) -> Vec<(Kind, &str)> {
        lex(source, language)
            .into_iter()
            .map(|t| (t.kind, &source[t.span]))
            .collect()
    }

    #[test]
    fn strings_comments_and_words() {
        let source = "hint \"a // b\"; // c\n/* { */ _x";
        assert_eq!(
            kinds(source, Language::Sqf),
            vec![
                (Kind::Word, "hint"),
                (Kind::String, "\"a // b\""),
                (Kind::Punct(';'), ";"),
                (Kind::LineComment, "// c"),
                (Kind::BlockComment, "/* { */"),
                (Kind::Word, "_x"),
            ]
        );
    }

    #[test]
    fn doubled_quotes_escape() {
        let source = r#""say ""hi""" x"#;
        assert_eq!(kinds(source, Language::Sqf)[0].1, r#""say ""hi""""#);
    }

    #[test]
    fn single_quotes_are_strings_only_in_sqf() {
        assert_eq!(kinds("'{'", Language::Sqf), vec![(Kind::String, "'{'")]);
        assert_eq!(kinds("'{'", Language::Config)[1], (Kind::Punct('{'), "{"));
    }

    #[test]
    fn directives_continue_over_backslashes() {
        let source = "#define A(x) \\\n    x + 1\nhint";
        assert_eq!(
            kinds(source, Language::Sqf),
            vec![
                (Kind::Directive, "#define A(x) \\\n    x + 1"),
                (Kind::Word, "hint"),
            ]
        );
    }

    #[test]
    fn hash_mid_line_is_not_a_directive() {
        assert_eq!(kinds("a # b", Language::Sqf)[1], (Kind::Punct('#'), "#"));
    }

    #[test]
    fn unterminated_string_stops_at_line_end() {
        let source = "hint \"oops\n{ }";
        let kinds = kinds(source, Language::Sqf);
        assert_eq!(kinds[1], (Kind::String, "\"oops"));
        assert_eq!(kinds[2], (Kind::Punct('{'), "{"));
    }

    #[test]
    fn non_ascii_punctuation() {
        assert_eq!(kinds("é", Language::Sqf), vec![(Kind::Punct('é'), "é")]);
    }

    #[test]
    fn matches_brackets() {
        let tokens = lex("{ [ { } ] }", Language::Sqf);
        assert_eq!(matching_close(&tokens, 0), Some(5));
        assert_eq!(matching_close(&tokens, 1), Some(4));
        assert_eq!(matching_close(&lex("{ {", Language::Sqf), 0), None);
    }

    #[test]
    fn parses_directive() {
        assert_eq!(
            directive("#include \"a.hpp\""),
            Some(("include", "\"a.hpp\""))
        );
        assert_eq!(directive("# define X 1"), Some(("define", "X 1")));
    }
}
