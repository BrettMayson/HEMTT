//! Conversions between LSP positions and byte offsets.
//!
//! LSP positions count UTF-16 code units by default, while Rust strings are
//! indexed by UTF-8 bytes. Mixing the two up slices strings off a char
//! boundary (a panic) or points a range at the wrong characters as soon as a
//! line holds anything outside ASCII, so every conversion goes through here.

use std::ops::Range;

use tower_lsp::lsp_types::{Position, Range as LspRange};

/// The byte offset of `position` in `text`, clamped to the end of its line
/// (or of the text), and never splitting a character.
#[must_use]
pub fn offset_at(text: &str, position: Position) -> usize {
    let mut line_start = 0;
    for _ in 0..position.line {
        match text[line_start..].find('\n') {
            Some(i) => line_start += i + 1,
            None => return text.len(),
        }
    }
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |i| line_start + i);
    let mut units = 0;
    for (i, c) in text[line_start..line_end].char_indices() {
        if units >= position.character as usize {
            return line_start + i;
        }
        units += c.len_utf16();
    }
    line_end
}

/// The LSP position of the byte `offset` in `text`.
#[must_use]
pub fn position_at(text: &str, offset: usize) -> Position {
    let offset = floor_char_boundary(text, offset);
    let before = &text[..offset];
    let line = before.matches('\n').count();
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let character: usize = before[line_start..].chars().map(char::len_utf16).sum();
    Position::new(to_u32(line), to_u32(character))
}

/// Byte offset to position lookups for many offsets into the same text,
/// without rescanning it from the start for each.
pub struct LineIndex<'a> {
    text: &'a str,
    line_starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    #[must_use]
    pub fn new(text: &'a str) -> Self {
        let line_starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { text, line_starts }
    }

    /// The zero-based line holding `offset`.
    #[must_use]
    pub fn line(&self, offset: usize) -> u32 {
        to_u32(self.line_starts.partition_point(|&start| start <= offset) - 1)
    }

    #[must_use]
    pub fn position(&self, offset: usize) -> Position {
        let offset = floor_char_boundary(self.text, offset);
        let line = self.line(offset);
        let start = self.line_starts[line as usize];
        let character: usize = self.text[start..offset].chars().map(char::len_utf16).sum();
        Position::new(line, to_u32(character))
    }

    #[must_use]
    pub fn range(&self, range: &Range<usize>) -> LspRange {
        LspRange::new(self.position(range.start), self.position(range.end))
    }
}

/// The LSP range of the byte `range` in `text`.
#[must_use]
pub fn range_at(text: &str, range: &Range<usize>) -> LspRange {
    LspRange::new(position_at(text, range.start), position_at(text, range.end))
}

/// The text of the line holding `offset`, up to `offset`.
#[must_use]
pub fn line_before(text: &str, offset: usize) -> &str {
    let offset = floor_char_boundary(text, offset);
    let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    &text[start..offset]
}

#[must_use]
pub const fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn floor_char_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[must_use]
pub fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::Position;

    use super::{LineIndex, line_before, offset_at, position_at};

    #[test]
    fn round_trips_ascii() {
        let text = "ab\ncd\n";
        for offset in 0..=text.len() {
            assert_eq!(offset_at(text, position_at(text, offset)), offset);
        }
        assert_eq!(position_at(text, 4), Position::new(1, 1));
    }

    /// `é` is two bytes and one UTF-16 unit, `𝄞` is four bytes and two units.
    #[test]
    fn counts_utf16_units() {
        let text = "é𝄞x";
        assert_eq!(position_at(text, text.len()), Position::new(0, 4));
        assert_eq!(offset_at(text, Position::new(0, 1)), 2);
        assert_eq!(offset_at(text, Position::new(0, 3)), 6);
        // a position inside a surrogate pair lands after the character
        assert_eq!(offset_at(text, Position::new(0, 2)), 6);
    }

    #[test]
    fn clamps_past_the_end() {
        let text = "ab\ncd";
        assert_eq!(offset_at(text, Position::new(0, 99)), 2);
        assert_eq!(offset_at(text, Position::new(9, 0)), text.len());
        assert_eq!(position_at(text, 99), Position::new(1, 2));
    }

    #[test]
    fn line_index_matches_position_at() {
        let text = "ab\né𝄞\n\nx";
        let index = LineIndex::new(text);
        for offset in 0..=text.len() {
            assert_eq!(
                index.position(offset),
                position_at(text, offset),
                "{offset}"
            );
        }
    }

    #[test]
    fn line_before_offset() {
        assert_eq!(line_before("ab\ncdé", 6), "cd");
        assert_eq!(line_before("ab\ncdé", 7), "cdé");
    }
}
