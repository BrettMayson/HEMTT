//! Converting between offsets in bytes and in characters

use std::ops::Range;

/// Converts between offsets in bytes and in characters of a text
///
/// Spans in the output of the preprocessor are in characters, but text is sliced by bytes, and
/// parsers report bytes. Most files are only ASCII, where they are the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CharIndex {
    /// Where each character that is more than a byte ends, in characters and in bytes
    wide: Vec<(usize, usize)>,
}

impl CharIndex {
    #[must_use]
    pub fn new(text: &str) -> Self {
        if text.is_ascii() {
            return Self::default();
        }
        Self {
            wide: text
                .char_indices()
                .enumerate()
                .filter(|(_, (_, c))| c.len_utf8() > 1)
                .map(|(chars, (bytes, c))| (chars + 1, bytes + c.len_utf8()))
                .collect(),
        }
    }

    #[must_use]
    /// The offset in characters, inside of a character it is the one after it
    pub fn to_char(&self, byte: usize) -> usize {
        match self.wide.partition_point(|(_, end)| *end <= byte) {
            0 => byte,
            n => {
                let (chars, bytes) = self.wide[n - 1];
                chars + (byte - bytes)
            }
        }
    }

    #[must_use]
    /// The offset in bytes
    pub fn to_byte(&self, char: usize) -> usize {
        match self.wide.partition_point(|(end, _)| *end <= char) {
            0 => char,
            n => {
                let (chars, bytes) = self.wide[n - 1];
                bytes + (char - chars)
            }
        }
    }

    #[must_use]
    pub fn to_chars(&self, bytes: Range<usize>) -> Range<usize> {
        self.to_char(bytes.start)..self.to_char(bytes.end)
    }

    #[must_use]
    pub fn to_bytes(&self, chars: Range<usize>) -> Range<usize> {
        self.to_byte(chars.start)..self.to_byte(chars.end)
    }
}

#[cfg(test)]
mod tests {
    use super::CharIndex;

    #[test]
    fn same_as_counting() {
        for text in ["", "abc", "ð", "aðb", "日本 x 語", "🍌🍌", "a🍌ðb\nc"] {
            let index = CharIndex::new(text);
            for (chars, (bytes, _)) in text.char_indices().enumerate() {
                assert_eq!(index.to_char(bytes), chars, "{text:?} at byte {bytes}");
                assert_eq!(index.to_byte(chars), bytes, "{text:?} at char {chars}");
            }
            let end = text.chars().count();
            assert_eq!(index.to_char(text.len()), end, "end of {text:?}");
            assert_eq!(index.to_byte(end), text.len(), "end of {text:?}");
        }
    }
}
