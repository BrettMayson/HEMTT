//! Formats SQF and config files
//!
//! Only white space is changed: the indentation, and the spaces in a line. Where lines end is up
//! to the author. [`format`] checks that nothing else is different before it returns.

mod lexer;
mod spacing;

use lexer::{Kind, Lexer, Token};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("{message}")]
    Syntax {
        /// In bytes
        at: usize,
        message: &'static str,
    },
    #[error("formatting would change more than white space, this is a bug in HEMTT")]
    Changed,
}

#[derive(Clone, Copy)]
pub enum Language<'a> {
    Sqf {
        /// If a name is a command, and not a macro
        is_command: &'a dyn Fn(&str) -> bool,
    },
    Config,
}

impl<'a> Language<'a> {
    #[must_use]
    /// The language of a file, if it is one that can be formatted
    pub fn from_filename(filename: &str, is_command: &'a dyn Fn(&str) -> bool) -> Option<Self> {
        let (_, extension) = filename.rsplit_once('.')?;
        match extension.to_ascii_lowercase().as_str() {
            "sqf" => Some(Self::Sqf { is_command }),
            "hpp" | "cpp" | "ext" | "rvmat" | "cfg" => Some(Self::Config),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indent {
    Spaces(usize),
    Tab,
}

impl Default for Indent {
    fn default() -> Self {
        Self::Spaces(4)
    }
}

impl Indent {
    fn write(self, depth: usize) -> String {
        match self {
            Self::Spaces(size) => " ".repeat(size * depth),
            Self::Tab => "\t".repeat(depth),
        }
    }

    /// How wide white space is
    fn width(self, space: &str) -> usize {
        let tab = match self {
            Self::Spaces(size) => size,
            Self::Tab => 4,
        };
        space.chars().map(|c| if c == '\t' { tab } else { 1 }).sum()
    }
}

/// Format a file
///
/// # Errors
/// [`Error::Syntax`] if a string, comment or macro doesn't end
pub fn format(source: &str, language: Language, indent: Indent) -> Result<String, Error> {
    let unix = source.replace("\r\n", "\n");
    let tokens = Lexer::run(&unix, language)?;
    let mut out = write(&tokens, language, indent);
    // Columns are kept while they are aligned, which can change when a line in them does
    for _ in 0..8 {
        let after = Lexer::run(&out, language).map_err(|_| Error::Changed)?;
        if !code(&tokens).eq(code(&after)) {
            return Err(Error::Changed);
        }
        let again = write(&after, language, indent);
        if again == out {
            break;
        }
        out = again;
    }
    Ok(if source.contains("\r\n") {
        out.replace('\n', "\r\n")
    } else {
        out
    })
}

/// Everything that is not white space
fn code<'a>(tokens: &'a [Token]) -> impl Iterator<Item = (Kind, String)> + 'a {
    tokens
        .iter()
        .filter(|token| !matches!(token.kind, Kind::Space | Kind::Newline))
        .map(|token| {
            let text = match token.kind {
                // lines in a comment move with it
                Kind::BlockComment => token
                    .text
                    .lines()
                    .map(str::trim)
                    .collect::<Vec<_>>()
                    .join("\n"),
                Kind::LineComment | Kind::Directive => token.text.trim_end().to_string(),
                _ => token.text.to_string(),
            };
            (token.kind, text)
        })
}

/// A bracket that is open, and how deep the line it is in is indented
///
/// What is in it is one level deeper than that line, also if the line opened several, like `[{`.
#[derive(Debug, Clone, Copy)]
struct Bracket {
    is_code: bool,
    line_depth: usize,
}

type Open = Vec<Bracket>;

fn write(tokens: &[Token], language: Language, indent: Indent) -> String {
    let mut out = String::new();
    let mut open = Open::new();
    let mut branches: Vec<Open> = Vec::new();
    // The original indentation of the last statement, for each number of open brackets
    let mut statements: Vec<usize> = Vec::new();
    let mut comments: Vec<Comment> = Vec::new();
    let mut in_value = false;
    let mut blank = 0;
    let mut previous: Option<Token> = None;
    let lines: Vec<&[Token]> = lines(tokens).collect();
    for (index, line) in lines.iter().enumerate() {
        let Some(first) = line.iter().position(|token| token.kind != Kind::Space) else {
            blank += 1;
            continue;
        };
        if blank > 0 && !out.is_empty() {
            out.push('\n');
        }
        blank = 0;
        let code = trim(&line[first..]);
        let before = if first == 0 { "" } else { line[0].text };
        if code[0].kind == Kind::Directive {
            follow_branches(code[0].text, &mut open, &mut branches);
            out.push_str(before);
            let text = code[0].text.trim_end();
            out.push_str(text);
            // An empty line after `\` is the end of the macro, without it the next line would be in it
            if text.ends_with('\\') {
                out.push('\n');
            }
            out.push('\n');
            continue;
        }
        // `};` at the start of a line closes what is before it
        let closing = code
            .iter()
            .filter(|token| token.kind != Kind::Space)
            .take_while(|token| is_close(token))
            .count();
        let mut depth = if closing == 0 {
            open.last().map_or(0, |bracket| bracket.line_depth + 1)
        } else {
            open.get(open.len().saturating_sub(closing))
                .map_or(0, |bracket| bracket.line_depth)
        };
        // Lines in other brackets are already indented
        if closing == 0
            && open.last().is_none_or(|bracket| bracket.is_code)
            && spacing::continues(previous.as_ref(), &code[0], language)
        {
            // Both are common, so it is up to the author
            let start = statements.get(open.len()).copied().unwrap_or_default();
            depth += usize::from(indent.width(before) > start);
        } else if closing == 0 {
            statements.resize(open.len() + 1, 0);
            statements[open.len()] = indent.width(before);
        }
        let space = indent.write(depth);
        out.push_str(&space);
        let columns = [index.checked_sub(1), index.checked_add(1)]
            .into_iter()
            .filter_map(|near| lines.get(near?))
            .flat_map(|near| columns(near))
            .collect::<Vec<_>>();
        let line_start = out.len() - space.len();
        write_line(
            &line[first..],
            language,
            in_value,
            &columns,
            (indent.width(before), indent.width(&space)),
            &mut out,
        );
        if let [before_comment @ .., comment] = code
            && comment.kind == Kind::LineComment
            && !before_comment.is_empty()
        {
            let at = out.len() - comment.text.trim_end().len();
            let in_front = &out[line_start + space.len()..at];
            comments.push(Comment {
                line: index,
                from: indent.width(before) + width(before_comment),
                to: indent.width(&space) + in_front.chars().count(),
                gap: in_front.len() - in_front.trim_end().len(),
                at,
            });
        }
        out.push('\n');
        follow_brackets(code, depth, &mut open);
        in_value = spacing::is_value(code, in_value);
        if let Some(last) = code.iter().rfind(|token| {
            !matches!(
                token.kind,
                Kind::Space | Kind::LineComment | Kind::BlockComment
            )
        }) {
            previous = Some(*last);
        }
    }
    align(&comments, &mut out);
    out
}

/// A comment at the end of a line
struct Comment {
    line: usize,
    /// The column it was at
    from: usize,
    /// The column it is at now
    to: usize,
    /// The number of spaces before it
    gap: usize,
    /// Where it is in the output
    at: usize,
}

/// Comments that were in one column stay in one, also if the code before them has another width now
fn align(comments: &[Comment], out: &mut String) {
    let columns = comments.chunk_by(|a, b| a.line + 1 == b.line && a.from == b.from);
    for column in columns.rev() {
        if column.iter().all(|comment| comment.to == column[0].to) {
            continue;
        }
        let gap = column.iter().map(|comment| comment.gap).min();
        let code = column.iter().map(|comment| comment.to - comment.gap).max();
        let to = code.unwrap_or_default() + gap.unwrap_or_default();
        for comment in column.iter().rev() {
            let spaces = " ".repeat(to + comment.gap - comment.to);
            out.replace_range(comment.at - comment.gap..comment.at, &spaces);
        }
    }
}

fn width(tokens: &[Token]) -> usize {
    tokens.iter().map(|token| token.text.chars().count()).sum()
}

/// The tokens of each line, a directive is a line by itself
fn lines<'a, 'b>(tokens: &'b [Token<'a>]) -> impl Iterator<Item = &'b [Token<'a>]> {
    tokens
        .split_inclusive(|token| token.kind == Kind::Newline)
        .map(|line| match line {
            [line @ .., last] if last.kind == Kind::Newline => line,
            line => line,
        })
}

fn trim<'a, 'b>(line: &'b [Token<'a>]) -> &'b [Token<'a>] {
    match line {
        [line @ .., last] if last.kind == Kind::Space => line,
        line => line,
    }
}

fn is_open(token: &Token) -> bool {
    ["(", "[", "{"].iter().any(|symbol| token.is(symbol))
}

fn is_close(token: &Token) -> bool {
    [")", "]", "}"].iter().any(|symbol| token.is(symbol))
}

fn follow_brackets(line: &[Token], line_depth: usize, open: &mut Open) {
    for token in line {
        if is_open(token) {
            open.push(Bracket {
                is_code: token.is("{"),
                line_depth,
            });
        } else if is_close(token) {
            open.pop();
        }
    }
}

/// Each branch of an `#ifdef` starts with the same brackets open
fn follow_branches(directive: &str, open: &mut Open, branches: &mut Vec<Open>) {
    let name: String = directive[1..]
        .trim_start()
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    match name.as_str() {
        "if" | "ifdef" | "ifndef" => branches.push(open.clone()),
        "else" | "elif" => {
            if let Some(start) = branches.last() {
                open.clone_from(start);
            }
        }
        "endif" => {
            branches.pop();
        }
        _ => {}
    }
}

#[derive(Debug, PartialEq, Eq)]
/// Something in a line that can be aligned with the same in another line
struct Column<'a> {
    at: usize,
    /// `None` for an element of an array, they can be anything
    text: Option<&'a str>,
}

impl<'a> Column<'a> {
    fn new(at: usize, previous: Option<&Token>, token: &Token<'a>) -> Self {
        let is_element = previous.is_some_and(|previous| previous.is(","));
        Self {
            at,
            text: (!is_element).then_some(token.text),
        }
    }
}

/// What is after a space in a line
fn columns<'a>(line: &[Token<'a>]) -> Vec<Column<'a>> {
    let mut at = 0;
    let mut previous = None;
    let mut after_space = false;
    let mut found = Vec::new();
    for token in line {
        if token.kind != Kind::Space {
            if after_space && previous.is_some() {
                found.push(Column::new(at, previous, token));
            }
            previous = Some(token);
        }
        after_space = token.kind == Kind::Space;
        at += token.text.chars().count();
    }
    found
}

/// `moved` is the width of the indentation before and after
fn write_line(
    line: &[Token],
    language: Language,
    in_value: bool,
    near: &[Column],
    moved: (usize, usize),
    out: &mut String,
) {
    let mut column = moved.0;
    let mut before: Vec<Token> = Vec::new();
    let mut space = "";
    let padded = spacing::padded(line, language);
    let mut previous_padded = false;
    for (token, is_padded) in line.iter().zip(padded) {
        if token.kind == Kind::Space {
            space = token.text;
            column += space.chars().count();
            continue;
        }
        if !before.is_empty() {
            let wanted = if previous_padded || (is_padded && token.is("}")) {
                " ".to_string()
            } else {
                spacing::between(&before, space, token, language, in_value)
            };
            let is_aligned = wanted == " "
                && space.len() > 1
                && near.contains(&Column::new(column, before.last(), token));
            out.push_str(if is_aligned { space } else { &wanted });
        }
        match token.kind {
            Kind::LineComment => out.push_str(token.text.trim_end()),
            Kind::BlockComment => push_comment(token.text, moved, out),
            _ => out.push_str(token.text),
        }
        column += token.text.chars().count();
        before.push(*token);
        previous_padded = is_padded && token.is("{");
        space = "";
    }
}

/// Move all lines of a comment by as much as the first one
fn push_comment(comment: &str, (from, to): (usize, usize), out: &mut String) {
    for (index, line) in comment.split('\n').enumerate() {
        if index == 0 {
            out.push_str(line.trim_end());
            continue;
        }
        out.push('\n');
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        let space = &line[..line.len() - line.trim_start().len()];
        if from == to {
            out.push_str(space);
        } else {
            let width = space
                .chars()
                .map(|c| if c == '\t' { 4 } else { 1 })
                .sum::<usize>();
            out.push_str(&" ".repeat((width + to).saturating_sub(from)));
        }
        out.push_str(text);
    }
}
