//! Folding ranges for SQF and config files.

use tower_lsp::lsp_types::{FoldingRange, FoldingRangeKind};
use url::Url;

use crate::{
    files::FileCache,
    lexer::{self, Kind, Language},
    text,
};

pub fn folding_ranges(url: &Url) -> Option<Vec<FoldingRange>> {
    let language = Language::from_url(url)?;
    let text = FileCache::get().text(url)?;
    Some(collect(&text, language))
}

fn collect(text: &str, language: Language) -> Vec<FoldingRange> {
    let tokens = lexer::lex(text, language);
    let index = text::LineIndex::new(text);
    let line = |offset: usize| index.line(offset);
    let mut ranges = Vec::new();
    let mut push = |start: u32, end: u32, kind: Option<FoldingRangeKind>| {
        if end > start {
            ranges.push(FoldingRange {
                start_line: start,
                end_line: end,
                kind,
                ..FoldingRange::default()
            });
        }
    };

    let mut brackets: Vec<(char, u32)> = Vec::new();
    // the `#if`/`#else` that opened each conditional block still open
    let mut conditionals: Vec<u32> = Vec::new();
    let mut regions: Vec<u32> = Vec::new();
    // the first and last line of the run of `//` comments being read
    let mut comment_run: Option<(u32, u32)> = None;

    for token in &tokens {
        let start = line(token.span.start);
        if token.kind != Kind::LineComment
            && let Some((first, last)) = comment_run.take()
        {
            push(first, last, Some(FoldingRangeKind::Comment));
        }
        match token.kind {
            Kind::Punct(open @ ('{' | '[' | '(')) => brackets.push((open, start)),
            Kind::Punct(close @ ('}' | ']' | ')')) => {
                let open = match close {
                    '}' => '{',
                    ']' => '[',
                    _ => '(',
                };
                // an unbalanced closer is skipped rather than unwinding
                // every fold opened before it
                if let Some(index) = brackets.iter().rposition(|(c, _)| *c == open) {
                    let (_, open_line) = brackets[index];
                    brackets.truncate(index);
                    push(open_line, start, None);
                }
            }
            Kind::BlockComment => {
                push(start, line(token.span.end), Some(FoldingRangeKind::Comment));
            }
            Kind::LineComment => {
                let body = token.text(text).trim_start_matches('/').trim_start();
                if body.starts_with("#region") || body.starts_with("region") {
                    regions.push(start);
                } else if body.starts_with("#endregion") || body.starts_with("endregion") {
                    if let Some(open) = regions.pop() {
                        push(open, start, Some(FoldingRangeKind::Region));
                    }
                } else {
                    comment_run = match comment_run {
                        Some((first, last)) if last + 1 == start => Some((first, start)),
                        Some((first, last)) => {
                            push(first, last, Some(FoldingRangeKind::Comment));
                            Some((start, start))
                        }
                        None => Some((start, start)),
                    };
                }
            }
            Kind::Directive => {
                let end = line(token.span.end);
                match lexer::directive(token.text(text)).map(|(name, _)| name) {
                    Some("if" | "ifdef" | "ifndef") => conditionals.push(start),
                    Some("else") => {
                        if let Some(open) = conditionals.pop() {
                            push(
                                open,
                                start.saturating_sub(1),
                                Some(FoldingRangeKind::Region),
                            );
                        }
                        conditionals.push(start);
                    }
                    Some("endif") => {
                        if let Some(open) = conditionals.pop() {
                            push(
                                open,
                                start.saturating_sub(1),
                                Some(FoldingRangeKind::Region),
                            );
                        }
                    }
                    Some("include") => {}
                    // a `#define` continued over several lines
                    _ => push(start, end, Some(FoldingRangeKind::Region)),
                }
            }
            _ => {}
        }
    }
    if let Some((first, last)) = comment_run {
        push(first, last, Some(FoldingRangeKind::Comment));
    }
    ranges.sort_by_key(|r| (r.start_line, r.end_line));
    ranges
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::FoldingRangeKind;

    use super::collect;
    use crate::lexer::Language;

    fn folds(text: &str, language: Language) -> Vec<(u32, u32, Option<FoldingRangeKind>)> {
        collect(text, language)
            .into_iter()
            .map(|r| (r.start_line, r.end_line, r.kind))
            .collect()
    }

    #[test]
    fn folds_multiline_blocks() {
        let text = "if (true) then {\n\thint \"a\";\n};";
        assert_eq!(folds(text, Language::Sqf), vec![(0, 2, None)]);
    }

    #[test]
    fn ignores_single_line_blocks() {
        assert_eq!(folds("private _x = {1};", Language::Sqf), vec![]);
    }

    #[test]
    fn folds_nested_blocks() {
        let text = "{\n\tif (true) then {\n\t\thint \"a\";\n\t};\n};";
        assert_eq!(folds(text, Language::Sqf), vec![(0, 4, None), (1, 3, None)]);
    }

    /// Brackets in strings and comments used to unbalance every fold after.
    #[test]
    fn brackets_in_strings_and_comments_are_ignored() {
        let text = "{\n\thint \"}\"; // }\n};";
        assert_eq!(folds(text, Language::Sqf), vec![(0, 2, None)]);
    }

    #[test]
    fn folds_comments() {
        let text = "/*\n * header\n */\n// a\n// b\nx = 1; // c";
        assert_eq!(
            folds(text, Language::Sqf),
            vec![
                (0, 2, Some(FoldingRangeKind::Comment)),
                (3, 4, Some(FoldingRangeKind::Comment)),
            ]
        );
    }

    #[test]
    fn folds_conditionals_and_defines() {
        let text = "#ifdef A\nx = 1;\n#else\nx = 2;\n#endif\n#define B(x) \\\n    x\n";
        assert_eq!(
            folds(text, Language::Config),
            vec![
                (0, 1, Some(FoldingRangeKind::Region)),
                (2, 3, Some(FoldingRangeKind::Region)),
                (5, 6, Some(FoldingRangeKind::Region)),
            ]
        );
    }

    #[test]
    fn folds_region_markers() {
        let text = "// #region Setup\nx = 1;\ny = 2;\n// #endregion";
        assert_eq!(
            folds(text, Language::Sqf),
            vec![(0, 3, Some(FoldingRangeKind::Region))]
        );
    }
}
