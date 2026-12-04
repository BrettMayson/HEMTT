//! The document outline.
//!
//! - Config: the class tree with each class's properties, so a large
//!   `CfgVehicles.hpp` can be navigated by class.
//! - SQF: functions assigned from code blocks (`_fnc = {...}`,
//!   `GVAR(handler) = {...}`) with what they declare nested inside, and
//!   private variables declared with `private` or `params`.
//! - Both: `#define`d macros.

use std::ops::Range;

use tower_lsp::lsp_types::{DocumentSymbol, SymbolKind};
use url::Url;

use crate::{
    files::FileCache,
    lexer::{self, Kind, Language, Token},
    text::LineIndex,
};

fn collect(text: &str, language: Language) -> Vec<DocumentSymbol> {
    let all = lexer::lex(text, language);
    let tokens = lexer::code(&all).cloned().collect::<Vec<_>>();
    let outline = Outline {
        text,
        tokens: &tokens,
        index: LineIndex::new(text),
    };
    match language {
        Language::Config => outline.config(0, tokens.len()),
        Language::Sqf => outline.sqf(0, tokens.len()),
    }
}

struct Outline<'a> {
    text: &'a str,
    tokens: &'a [Token],
    index: LineIndex<'a>,
}

impl Outline<'_> {
    fn is_word(&self, i: usize, word: &str) -> bool {
        self.tokens
            .get(i)
            .is_some_and(|t| t.kind == Kind::Word && t.text(self.text) == word)
    }

    fn is_punct(&self, i: usize, c: char) -> bool {
        self.tokens.get(i).is_some_and(|t| t.is_punct(c))
    }

    /// A name at `i`: a word, or a macro call like `GVAR(name)` written
    /// without spaces. Returns its byte span and the index after it.
    fn name(&self, i: usize) -> Option<(Range<usize>, usize)> {
        let token = self.tokens.get(i)?;
        if token.kind != Kind::Word {
            return None;
        }
        if self.is_punct(i + 1, '(') && self.tokens[i + 1].span.start == token.span.end {
            let close = lexer::matching_close(self.tokens, i + 1)?;
            return Some((token.span.start..self.tokens[close].span.end, close + 1));
        }
        Some((token.span.clone(), i + 1))
    }

    /// The index of the first `;` at this depth from `i`, or the token that
    /// closes the enclosing block if a semicolon is missing.
    fn statement_end(&self, mut i: usize, end: usize) -> usize {
        while i < end {
            match self.tokens[i].kind {
                Kind::Punct(';' | '}' | ']' | ')') => return i,
                Kind::Punct('{' | '[' | '(') => {
                    i = lexer::matching_close(self.tokens, i).map_or(end, |c| c + 1);
                }
                _ => i += 1,
            }
        }
        end
    }

    /// The span from the token at `from` to the end of the token at `to`.
    fn span(&self, from: usize, to: usize) -> Range<usize> {
        let to = to.min(self.tokens.len().saturating_sub(1));
        self.tokens[from].span.start..self.tokens[to].span.end.max(self.tokens[from].span.end)
    }

    #[allow(deprecated)] // `DocumentSymbol::deprecated` has no builder, must be named
    fn symbol(
        &self,
        name: String,
        detail: Option<String>,
        kind: SymbolKind,
        range: &Range<usize>,
        selection: &Range<usize>,
        children: Vec<DocumentSymbol>,
    ) -> DocumentSymbol {
        DocumentSymbol {
            name,
            detail,
            kind,
            tags: None,
            deprecated: None,
            range: self.index.range(range),
            selection_range: self.index.range(selection),
            children: (!children.is_empty()).then_some(children),
        }
    }

    /// The value of a statement from `from` to `to`, on one line and cut
    /// short, to show next to a property's name.
    fn preview(&self, from: usize, to: usize) -> Option<String> {
        if from >= to {
            return None;
        }
        let raw = &self.text[self.tokens[from].span.start..self.tokens[to - 1].span.end];
        let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(if flat.chars().count() > 60 {
            format!("{}…", flat.chars().take(59).collect::<String>())
        } else {
            flat
        })
    }

    fn config(&self, mut i: usize, end: usize) -> Vec<DocumentSymbol> {
        let mut symbols = Vec::new();
        while i < end {
            if self.is_word(i, "class")
                && let Some((name, mut next)) = self.name(i + 1)
            {
                let mut detail = None;
                if self.is_punct(next, ':')
                    && let Some((parent, after)) = self.name(next + 1)
                {
                    detail = Some(format!(": {}", &self.text[parent]));
                    next = after;
                }
                if self.is_punct(next, '{') {
                    let close = lexer::matching_close(self.tokens, next).unwrap_or(end);
                    let children = self.config(next + 1, close.min(end));
                    let last = if self.is_punct(close + 1, ';') {
                        close + 1
                    } else {
                        close
                    };
                    symbols.push(self.symbol(
                        self.text[name.clone()].to_string(),
                        detail,
                        SymbolKind::CLASS,
                        &self.span(i, last),
                        &name,
                        children,
                    ));
                    i = last + 1;
                } else {
                    let last = self.statement_end(next, end);
                    symbols.push(self.symbol(
                        self.text[name.clone()].to_string(),
                        detail.or_else(|| Some("external".to_string())),
                        SymbolKind::CLASS,
                        &self.span(i, last),
                        &name,
                        Vec::new(),
                    ));
                    i = last + 1;
                }
                continue;
            }
            if self.is_word(i, "delete") || self.is_word(i, "import") {
                i = self.statement_end(i, end) + 1;
                continue;
            }
            if let Some((name, mut next)) = self.name(i) {
                let is_array = self.is_punct(next, '[') && self.is_punct(next + 1, ']');
                if is_array {
                    next += 2;
                }
                if self.is_punct(next, '+') {
                    next += 1;
                }
                if self.is_punct(next, '=') {
                    let last = self.statement_end(next + 1, end);
                    let label = if is_array {
                        format!("{}[]", &self.text[name.clone()])
                    } else {
                        self.text[name.clone()].to_string()
                    };
                    symbols.push(self.symbol(
                        label,
                        self.preview(next + 1, last),
                        if is_array {
                            SymbolKind::ARRAY
                        } else {
                            SymbolKind::PROPERTY
                        },
                        &self.span(i, last),
                        &name,
                        Vec::new(),
                    ));
                    i = last + 1;
                    continue;
                }
            }
            i += 1;
        }
        symbols
    }

    fn sqf(&self, mut i: usize, end: usize) -> Vec<DocumentSymbol> {
        let mut symbols = Vec::new();
        while i < end {
            // `private _x`
            if self.is_word_ci(i, "private")
                && let Some(next) = self.tokens.get(i + 1)
                && next.kind == Kind::Word
                && next.text(self.text).starts_with('_')
            {
                symbols.push(self.variable(&next.span, None));
                i += 2;
                continue;
            }
            // `params [...]` and `private [...]`
            if (self.is_word_ci(i, "params") || self.is_word_ci(i, "private"))
                && self.is_punct(i + 1, '[')
            {
                let close = lexer::matching_close(self.tokens, i + 1).unwrap_or(end);
                let detail = self.is_word_ci(i, "params").then(|| "param".to_string());
                for j in i + 2..close.min(end) {
                    let item = &self.tokens[j];
                    if item.kind == Kind::String {
                        let inner = item.span.start + 1..item.span.end.saturating_sub(1);
                        if self.text[inner.clone()].starts_with('_') {
                            symbols.push(self.variable(&inner, detail.clone()));
                        }
                    }
                }
                i = close + 1;
                continue;
            }
            // `name = {...}`
            if let Some((name, next)) = self.name(i)
                && self.is_punct(next, '=')
                && !self.is_punct(next + 1, '=')
                && self.is_punct(next + 1, '{')
            {
                let close = lexer::matching_close(self.tokens, next + 1).unwrap_or(end);
                let children = self.sqf(next + 2, close.min(end));
                symbols.push(self.symbol(
                    self.text[name.clone()].to_string(),
                    None,
                    SymbolKind::FUNCTION,
                    &self.span(i, close),
                    &name,
                    children,
                ));
                i = close + 1;
                continue;
            }
            i += 1;
        }
        symbols
    }

    fn is_word_ci(&self, i: usize, word: &str) -> bool {
        self.tokens
            .get(i)
            .is_some_and(|t| t.kind == Kind::Word && t.text(self.text).eq_ignore_ascii_case(word))
    }

    fn variable(&self, span: &Range<usize>, detail: Option<String>) -> DocumentSymbol {
        self.symbol(
            self.text[span.clone()].to_string(),
            detail,
            SymbolKind::VARIABLE,
            span,
            span,
            Vec::new(),
        )
    }
}

/// `#define`s, which the lexer keeps as whole directive tokens.
fn macros(text: &str, tokens: &[Token], index: &LineIndex<'_>) -> Vec<DocumentSymbol> {
    tokens
        .iter()
        .filter(|t| t.kind == Kind::Directive)
        .filter_map(|t| {
            let (name, args) = lexer::directive(t.text(text))?;
            if name != "define" {
                return None;
            }
            let macro_name = args
                .split(|c: char| !crate::text::is_word_char(c))
                .next()
                .filter(|n| !n.is_empty())?;
            let offset = t.span.start + t.text(text).find(macro_name)?;
            let selection = offset..offset + macro_name.len();
            #[allow(deprecated)]
            Some(DocumentSymbol {
                name: macro_name.to_string(),
                detail: Some("macro".to_string()),
                kind: SymbolKind::CONSTANT,
                tags: None,
                deprecated: None,
                range: index.range(&t.span),
                selection_range: index.range(&selection),
                children: None,
            })
        })
        .collect()
}

/// The outline, with `#define`s merged in, in document order.
pub fn document_symbols(url: &Url) -> Option<Vec<DocumentSymbol>> {
    let language = Language::from_url(url)?;
    let text = FileCache::get().text(url)?;
    let tokens = lexer::lex(&text, language);
    let index = LineIndex::new(&text);
    let mut symbols = collect(&text, language);
    symbols.extend(macros(&text, &tokens, &index));
    symbols.sort_by_key(|s| s.range.start);
    Some(symbols)
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::{DocumentSymbol, SymbolKind};

    use super::collect;
    use crate::lexer::Language;

    fn tree(symbols: &[DocumentSymbol]) -> Vec<String> {
        let mut out = Vec::new();
        for s in symbols {
            out.push(format!(
                "{} {:?} {}",
                s.name,
                s.kind,
                s.detail.clone().unwrap_or_default()
            ));
            if let Some(children) = &s.children {
                out.extend(tree(children).into_iter().map(|c| format!("  {c}")));
            }
        }
        out
    }

    #[test]
    fn config_class_tree() {
        let text = r#"
class CfgPatches {
    class ADDON {
        units[] = {};
        requiredVersion = REQUIRED_VERSION;
        // class Fake {};
    };
};
class CfgVehicles {
    class Car;
    class GVAR(truck): Car {
        displayName = "Truck";
        weights[] += {1, 2};
    };
    delete Old;
};
"#;
        assert_eq!(
            tree(&collect(text, Language::Config)),
            vec![
                "CfgPatches Class ",
                "  ADDON Class ",
                "    units[] Array {}",
                "    requiredVersion Property REQUIRED_VERSION",
                "CfgVehicles Class ",
                "  Car Class external",
                "  GVAR(truck) Class : Car",
                "    displayName Property \"Truck\"",
                "    weights[] Array {1, 2}",
            ]
        );
    }

    #[test]
    fn sqf_functions_and_variables() {
        let text = r#"
params ["_unit", ["_count", 0]];
private _total = 0;
GVAR(handler) = {
    params ["_event"];
    private _inner = 1;
};
if (true) then {
    private _nested = 2;
};
_x == {};
"#;
        assert_eq!(
            tree(&collect(text, Language::Sqf)),
            vec![
                "_unit Variable param",
                "_count Variable param",
                "_total Variable ",
                "GVAR(handler) Function ",
                "  _event Variable param",
                "  _inner Variable ",
                "_nested Variable ",
            ]
        );
    }

    #[test]
    fn half_typed_files_do_not_panic() {
        for text in [
            "class A {",
            "class",
            "x[] =",
            "f = {",
            "params [\"_a\"",
            "class A: {",
        ] {
            collect(text, Language::Config);
            collect(text, Language::Sqf);
        }
    }

    #[test]
    fn macros_are_listed() {
        let text = "#define A 1\n#define B(x) x\nclass C {};";
        let tokens = crate::lexer::lex(text, Language::Config);
        let index = crate::text::LineIndex::new(text);
        let names: Vec<_> = super::macros(text, &tokens, &index)
            .into_iter()
            .map(|s| (s.name, s.kind))
            .collect();
        assert_eq!(
            names,
            vec![
                ("A".to_string(), SymbolKind::CONSTANT),
                ("B".to_string(), SymbolKind::CONSTANT)
            ]
        );
    }
}
