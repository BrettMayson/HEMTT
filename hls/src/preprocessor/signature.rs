use hemtt_workspace::reporting::Definition;
use tower_lsp::lsp_types::{
    ParameterInformation, ParameterLabel, SignatureHelp, SignatureHelpParams, SignatureInformation,
};

use crate::{files::FileCache, text};

use super::PreprocessorAnalyzer;

impl PreprocessorAnalyzer {
    pub async fn signature_help(&self, params: &SignatureHelpParams) -> Option<SignatureHelp> {
        let url = &params.text_document_position_params.text_document.uri;
        let text = FileCache::get().text(url)?;
        let offset = text::offset_at(&text, params.text_document_position_params.position);
        let line = text::line_before(&text, offset);
        let (name, name_end) = find_name(line);
        if name.is_empty() {
            return None;
        }
        let arg = active_argument(&line[name_end..]);
        let (_, _, entry) = self.lookup(url).await?;
        let (_, def) = entry.cache.macros.get(name)?.first()?;
        let Definition::Function(def) = def else {
            return None;
        };
        let args = def
            .args()
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<Vec<_>>();
        Some(SignatureHelp {
            signatures: vec![SignatureInformation {
                label: format!("{name}({})", args.join(", ")),
                documentation: None,
                parameters: Some(
                    args.into_iter()
                        .map(|arg| ParameterInformation {
                            label: ParameterLabel::Simple(arg),
                            documentation: None,
                        })
                        .collect(),
                ),
                active_parameter: Some(text::to_u32(arg)),
            }],
            active_signature: Some(0),
            active_parameter: None,
        })
    }
}

/// The index of the argument being typed, from the text after the macro's
/// `(`. Commas inside nested brackets don't count, so an `ARR_N(...)` call is
/// the single argument it is written as.
fn active_argument(args: &str) -> usize {
    let mut depth = 0usize;
    let mut arg = 0;
    for c in args.chars().skip(1) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => arg += 1,
            _ => {}
        }
    }
    arg
}

#[allow(clippy::doc_markdown)]
/// Find the name of the function in the text
/// picture[] = {ARR_2 // ""
/// picture[] = {ARR_2(1, // ARR_2
/// picture[] = QUOTE(Hello // QUOTE
/// picture[] = QUOTE(ARR_2 // QUOTE
/// picture[] = QUOTE(ARR_2(1, // ARR_2
/// picture[] = QUOTE([ARR_2(1,2)] call // QUOTE
pub fn find_name(text: &str) -> (&str, usize) {
    if !text.contains('(') {
        return ("", 0);
    }
    // find the last open paren, without a closing paren
    let mut parens = 0;
    let end = text
        .char_indices()
        .rev()
        .find_map(|(i, c)| {
            if c == ')' {
                parens += 1;
            } else if c == '(' {
                if parens == 0 {
                    return Some(i);
                }
                parens -= 1;
            }
            None
        })
        .unwrap_or(0);
    let start = text[..end]
        .char_indices()
        .rev()
        .find(|(_, c)| !crate::text::is_word_char(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    (&text[start..end], end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_argument_skips_nested_commas() {
        assert_eq!(active_argument("("), 0);
        assert_eq!(active_argument("(a, "), 1);
        assert_eq!(active_argument("(ARR_2(1,2), "), 1);
        assert_eq!(active_argument("([1,2], {a, b}, c"), 2);
        // more closers than openers must not underflow
        assert_eq!(active_argument("(a)), b"), 1);
    }

    #[test]
    fn test_find_name() {
        assert_eq!(find_name("picture[] = {ARR_2").0, "");
        assert_eq!(find_name("picture[] = {ARR_2(1").0, "ARR_2");
        assert_eq!(find_name("picture[] = QUOTE(Hello").0, "QUOTE");
        assert_eq!(find_name("picture[] = QUOTE(ARR_2").0, "QUOTE");
        assert_eq!(find_name("picture[] = QUOTE(ARR_2(1").0, "ARR_2");
        assert_eq!(find_name("picture[] = QUOTE([ARR_2(1,2)] call").0, "QUOTE");
        assert_eq!(find_name("GVAR(").0, "GVAR");
        // a multi-byte character before the name must not split the slice
        assert_eq!(find_name("é(").0, "");
        assert_eq!(find_name("\"é\" GVAR(").0, "GVAR");
    }
}
