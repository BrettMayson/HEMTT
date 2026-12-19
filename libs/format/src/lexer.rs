//! Splits a file into tokens, with every character of the file in one of them

use crate::{Error, Language};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An identifier, a number, or a macro with its arguments
    Word,
    String,
    /// Brackets and operators
    Symbol,
    LineComment,
    BlockComment,
    /// A preprocessor line, with the lines it continues on
    Directive,
    Space,
    Newline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token<'a> {
    pub kind: Kind,
    pub text: &'a str,
}

impl Token<'_> {
    pub fn is(&self, symbol: &str) -> bool {
        self.kind == Kind::Symbol && self.text == symbol
    }
}

const SYMBOLS: [&str; 9] = ["##", ">>", "==", "!=", ">=", "<=", "&&", "||", "+="];

pub struct Lexer<'a> {
    source: &'a str,
    at: usize,
    language: Language<'a>,
}

impl<'a> Lexer<'a> {
    pub fn run(source: &'a str, language: Language<'a>) -> Result<Vec<Token<'a>>, Error> {
        let mut lexer = Self {
            source,
            at: 0,
            language,
        };
        let mut tokens = Vec::new();
        let mut line_start = true;
        while lexer.at < source.len() {
            let start = lexer.at;
            let kind = lexer.next(line_start)?;
            line_start = match kind {
                Kind::Newline | Kind::Directive => true,
                Kind::Space => line_start,
                _ => false,
            };
            tokens.push(Token {
                kind,
                text: &source[start..lexer.at],
            });
        }
        Ok(tokens)
    }

    fn rest(&self) -> &'a str {
        &self.source[self.at..]
    }

    /// Continue until the character doesn't match
    fn skip(&mut self, matches: impl Fn(char) -> bool) {
        let rest = self.rest();
        self.at += rest.find(|c| !matches(c)).unwrap_or(rest.len());
    }

    const fn error(at: usize, message: &'static str) -> Error {
        Error::Syntax { at, message }
    }

    fn next(&mut self, line_start: bool) -> Result<Kind, Error> {
        let rest = self.rest();
        let first = rest.chars().next().expect("not at the end");
        Ok(match first {
            '\n' => {
                self.at += 1;
                Kind::Newline
            }
            _ if first.is_whitespace() => {
                self.skip(|c| c != '\n' && c.is_whitespace());
                Kind::Space
            }
            '#' if line_start => {
                self.directive()?;
                Kind::Directive
            }
            '"' | '\'' => {
                self.string(first)?;
                Kind::String
            }
            _ if rest.starts_with("//") => {
                self.skip(|c| c != '\n');
                Kind::LineComment
            }
            _ if rest.starts_with("/*") => {
                self.block_comment()?;
                Kind::BlockComment
            }
            _ if is_word(first) || is_decimal(rest) => {
                self.word()?;
                Kind::Word
            }
            _ => {
                let symbol = SYMBOLS.iter().find(|symbol| rest.starts_with(**symbol));
                self.at += symbol.map_or_else(|| first.len_utf8(), |symbol| symbol.len());
                Kind::Symbol
            }
        })
    }

    fn string(&mut self, quote: char) -> Result<(), Error> {
        let start = self.at;
        loop {
            self.at += 1;
            let Some(end) = self.rest().find(quote) else {
                return Err(Self::error(start, "this string does not end"));
            };
            self.at += end + 1;
            if !self.rest().starts_with(quote) {
                return Ok(());
            }
        }
    }

    fn block_comment(&mut self) -> Result<(), Error> {
        let Some(end) = self.rest()[2..].find("*/") else {
            return Err(Self::error(self.at, "this comment does not end"));
        };
        self.at += end + 4;
        Ok(())
    }

    /// Until the end of the line, or of the last line it continues on
    fn directive(&mut self) -> Result<(), Error> {
        while let Some(c) = self.rest().chars().next() {
            if c == '\n' {
                let before = self.source[..self.at].trim_end_matches('\r');
                if !before.ends_with('\\') {
                    break;
                }
                self.at += 1;
            } else if self.rest().starts_with("/*") {
                self.block_comment()?;
            } else if self.rest().starts_with("//") {
                self.skip(|c| c != '\n');
            } else {
                self.at += c.len_utf8();
            }
        }
        Ok(())
    }

    fn word(&mut self) -> Result<(), Error> {
        loop {
            let start = self.at;
            let rest = self.rest();
            if is_decimal(rest) || rest.starts_with(|c: char| c.is_ascii_digit()) {
                self.number();
            }
            self.skip(is_word);
            if !self.rest().starts_with('(') {
                return Ok(());
            }
            // What is in the brackets of a macro can be turned into a string or be joined with
            // something, so a space in it can matter. Commands can also be right before a bracket.
            // `LOG` is a macro, `log` is a command.
            let name = &self.source[start..self.at];
            if let Language::Sqf { is_command } = self.language
                && name.contains(|c: char| c.is_ascii_lowercase())
                && is_command(name)
            {
                return Ok(());
            }
            self.arguments()?;
            // `GVAR(name)_suffix`
            if !self.rest().starts_with(is_word) {
                return Ok(());
            }
        }
    }

    fn number(&mut self) {
        let rest = self.rest();
        if rest.len() > 1
            && rest.as_bytes()[0] == b'0'
            && rest.as_bytes()[1].eq_ignore_ascii_case(&b'x')
        {
            return;
        }
        self.skip(|c| c.is_ascii_digit());
        if self.rest().starts_with('.') {
            self.at += 1;
            self.skip(|c| c.is_ascii_digit());
        }
        let exponent = self.rest();
        if exponent.starts_with(['e', 'E']) {
            let digits = exponent[1..].trim_start_matches(['+', '-']);
            if digits.starts_with(|c: char| c.is_ascii_digit()) {
                self.at += exponent.len() - digits.len();
            }
        }
    }

    /// The arguments of a macro, with the brackets
    fn arguments(&mut self) -> Result<(), Error> {
        let start = self.at;
        let mut depth = 0;
        while let Some(c) = self.rest().chars().next() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                '"' => {
                    self.string(c)?;
                    continue;
                }
                _ if self.rest().starts_with("/*") => {
                    self.block_comment()?;
                    continue;
                }
                _ => {}
            }
            self.at += c.len_utf8();
            if depth == 0 {
                return Ok(());
            }
        }
        Err(Self::error(start, "this bracket is not closed"))
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `.5`
fn is_decimal(rest: &str) -> bool {
    rest.strip_prefix('.')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}
