use std::sync::{Arc, LazyLock};

use dashmap::DashMap;
use ropey::Rope;
use url::Url;

use tower_lsp::lsp_types::{Position, TextDocumentContentChangeEvent};

use crate::{TextDocumentItem, TextInformation};

#[derive(Clone)]
pub struct FileCache {
    ropes: Arc<DashMap<Url, Rope>>,
}

impl FileCache {
    pub fn get() -> Self {
        static SINGLETON: LazyLock<FileCache> = LazyLock::new(|| FileCache {
            ropes: Arc::new(DashMap::new()),
        });
        (*SINGLETON).clone()
    }

    pub fn text(&self, url: &Url) -> Option<String> {
        self.ropes.get(url).map(|r| r.value().to_string())
    }

    pub fn insert(&self, url: Url, text: Rope) {
        self.ropes.insert(url, text);
    }

    pub fn entry(&'_ self, url: Url) -> dashmap::Entry<'_, Url, Rope> {
        self.ropes.entry(url)
    }

    pub fn is_open(&self, url: &Url) -> bool {
        self.ropes.contains_key(url)
    }

    pub fn on_change(&self, document: &TextDocumentItem<'_>) {
        match &document.text {
            TextInformation::Full(text) => {
                self.insert(document.uri.clone(), Rope::from_str(text));
            }
            TextInformation::Changes(changes) => {
                let mut rope = self
                    .entry(document.uri.clone())
                    .or_insert_with(|| Rope::from_str(""));
                for change in changes {
                    apply_change(&mut rope, change);
                }
            }
        }
    }

    pub fn on_close(&self, url: &Url) {
        self.ropes.remove(url);
    }
}

/// Apply one content change. A change without a range replaces the whole
/// document; positions count UTF-16 code units, not chars.
fn apply_change(rope: &mut Rope, change: &TextDocumentContentChangeEvent) {
    let Some(range) = change.range else {
        *rope = Rope::from_str(&change.text);
        return;
    };
    let start = char_index(rope, range.start);
    let end = char_index(rope, range.end).max(start);
    rope.remove(start..end);
    rope.insert(start, &change.text);
}

/// The char index of an LSP position, clamped to the end of its line.
fn char_index(rope: &Rope, position: Position) -> usize {
    let line = position.line as usize;
    if line >= rope.len_lines() {
        return rope.len_chars();
    }
    let line_start = rope.line_to_char(line);
    let line_slice = rope.line(line);
    // the line ending is not part of the line a position can point into
    let ending = line_slice
        .chars_at(line_slice.len_chars())
        .reversed()
        .take_while(|c| *c == '\n' || *c == '\r')
        .count();
    let line_utf16 = line_slice.len_utf16_cu() - ending;
    let units = (position.character as usize).min(line_utf16);
    line_start + line_slice.utf16_cu_to_char(units)
}

#[cfg(test)]
mod tests {
    use ropey::Rope;
    use tower_lsp::lsp_types::{Position, Range, TextDocumentContentChangeEvent};

    use super::apply_change;

    fn change(
        range: Option<((u32, u32), (u32, u32))>,
        text: &str,
    ) -> TextDocumentContentChangeEvent {
        TextDocumentContentChangeEvent {
            range: range.map(|(s, e)| Range::new(Position::new(s.0, s.1), Position::new(e.0, e.1))),
            range_length: None,
            text: text.to_string(),
        }
    }

    #[test]
    fn replaces_range() {
        let mut rope = Rope::from_str("hint \"a\";\nhint \"b\";");
        apply_change(&mut rope, &change(Some(((1, 6), (1, 7))), "c"));
        assert_eq!(rope.to_string(), "hint \"a\";\nhint \"c\";");
    }

    #[test]
    fn full_change_replaces_everything() {
        let mut rope = Rope::from_str("old");
        apply_change(&mut rope, &change(None, "new"));
        assert_eq!(rope.to_string(), "new");
    }

    /// `𝄞` is one char but two UTF-16 code units.
    #[test]
    fn positions_are_utf16() {
        let mut rope = Rope::from_str("\"𝄞\" x");
        apply_change(&mut rope, &change(Some(((0, 5), (0, 6))), "y"));
        assert_eq!(rope.to_string(), "\"𝄞\" y");
    }

    #[test]
    fn clamps_out_of_range_positions() {
        let mut rope = Rope::from_str("ab");
        apply_change(&mut rope, &change(Some(((0, 9), (5, 0))), "c"));
        assert_eq!(rope.to_string(), "abc");
    }
}
