use arma3_wiki::model::{Call, Command, Function, Syntax};
use tower_lsp::lsp_types::{
    ParameterInformation, ParameterLabel, SignatureHelp, SignatureHelpParams, SignatureInformation,
};

use crate::{
    files::FileCache,
    lexer::{self, Kind, Language},
    text,
    workspace::EditorWorkspaces,
};

use super::{
    SqfAnalyzer,
    hover::{argument_label, function_usage},
};

impl SqfAnalyzer {
    /// Signature help for an Arma 3 command near the cursor, or for the
    /// function called by the statement the cursor is in.
    pub async fn signature_help(&self, params: &SignatureHelpParams) -> Option<SignatureHelp> {
        let url = &params.text_document_position_params.text_document.uri;
        if !std::path::Path::new(url.path())
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sqf"))
        {
            return None;
        }
        let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
        let database = self.get_database(&workspace).ok()?;
        let text = FileCache::get().text(url)?;
        let offset = text::offset_at(&text, params.text_document_position_params.position);
        // the arguments of a function are written before its name
        if let Some(function) = called_function(&text, offset)
            && let Some(function) = database.wiki().functions().get(function)
            && !function.syntax().is_empty()
        {
            return Some(signature_help(
                function
                    .syntax()
                    .iter()
                    .map(|syntax| function_signature(function, syntax))
                    .collect(),
            ));
        }
        let word = nearest_command_word(text::line_before(&text, offset))?;
        let command = database.wiki().commands().get(word)?;
        if command.syntax().is_empty() {
            return None;
        }
        Some(signature_help(
            command
                .syntax()
                .iter()
                .map(|syntax| signature_information(command, syntax))
                .collect(),
        ))
    }
}

const fn signature_help(signatures: Vec<SignatureInformation>) -> SignatureHelp {
    SignatureHelp {
        signatures,
        active_signature: Some(0),
        active_parameter: None,
    }
}

/// The function called with the array the cursor is in, as in
/// `[unit, |] call ace_example_fnc_name`, unless the cursor is at the argument
/// of a command inside the array.
fn called_function(text: &str, offset: usize) -> Option<&str> {
    let line = text::line_before(text, offset);
    let element = line.rfind(['[', ',']).map_or(line, |i| &line[i + 1..]);
    if element.contains(' ') && nearest_command_word(element.trim_start()).is_some() {
        return None;
    }
    let tokens = lexer::lex(text, Language::Sqf);
    let mut tokens = tokens
        .iter()
        .filter(|t| !matches!(t.kind, Kind::LineComment | Kind::BlockComment))
        .skip_while(|t| t.span.start < offset);
    let mut depth = 0_usize;
    loop {
        match tokens.next()?.kind {
            Kind::Punct('[' | '(' | '{') => depth += 1,
            Kind::Punct(']') if depth == 0 => break,
            Kind::Punct(')' | '}' | ';') if depth == 0 => return None,
            Kind::Punct(']' | ')' | '}') => depth -= 1,
            _ => {}
        }
    }
    let keyword = tokens.next()?.text(text);
    if !["call", "spawn"]
        .iter()
        .any(|k| keyword.eq_ignore_ascii_case(k))
    {
        return None;
    }
    tokens
        .next()
        .filter(|t| t.kind == Kind::Word)
        .map(|t| t.text(text))
}

/// A function's arguments are written as one array, before its name.
fn function_signature(function: &Function, syntax: &Syntax) -> SignatureInformation {
    let parameters = match syntax.call() {
        Call::Nular => Vec::new(),
        Call::Unary(args) | Call::Binary(_, args) => {
            vec![parameter_information(&argument_label(args))]
        }
    };
    SignatureInformation {
        label: function_usage(function, syntax.call()),
        documentation: None,
        active_parameter: (!parameters.is_empty()).then_some(0),
        parameters: Some(parameters),
    }
}

/// `lhs` is always already fully typed by the time `nearest_command_word`
/// resolves to a binary command (the command comes after the `lhs` in text),
/// so the parameter currently being typed is always the `rhs`.
fn signature_information(command: &Command, syntax: &Syntax) -> SignatureInformation {
    let (label, parameters, active_parameter) = match syntax.call() {
        Call::Nular => (command.name().to_string(), Vec::new(), None),
        Call::Unary(rhs) => {
            let rhs_label = argument_label(rhs);
            (
                format!("{} {rhs_label}", command.name()),
                vec![parameter_information(&rhs_label)],
                Some(0),
            )
        }
        Call::Binary(lhs, rhs) => {
            let lhs_label = argument_label(lhs);
            let rhs_label = argument_label(rhs);
            (
                format!("{lhs_label} {} {rhs_label}", command.name()),
                vec![
                    parameter_information(&lhs_label),
                    parameter_information(&rhs_label),
                ],
                Some(1),
            )
        }
    };
    SignatureInformation {
        label,
        documentation: None,
        parameters: Some(parameters),
        active_parameter,
    }
}

fn parameter_information(label: &str) -> ParameterInformation {
    ParameterInformation {
        label: ParameterLabel::Simple(label.to_string()),
        documentation: None,
    }
}

/// The nearest command-like word before the cursor: the word immediately
/// before the cursor if it's already a full word, otherwise the first
/// alphabetic word found scanning backwards, skipping over quoted strings
/// and non-alphabetic tokens (numbers, punctuation) along the way. Stops at
/// the start of the current statement (`;`, `{`, `}`) so a previous
/// statement's (or the enclosing block's) command is never picked up.
fn nearest_command_word(line: &str) -> Option<&str> {
    let bytes = line.as_bytes();
    let mut i = line.len();
    while i > 0 {
        let b = bytes[i - 1];
        if b == b';' || b == b'{' || b == b'}' {
            return None;
        }
        if b == b'"' || b == b'\'' {
            let quote = b;
            i -= 1;
            while i > 0 && bytes[i - 1] != quote {
                i -= 1;
            }
            i = i.saturating_sub(1);
            continue;
        }
        if is_word_byte(b) {
            let end = i;
            while i > 0 && is_word_byte(bytes[i - 1]) {
                i -= 1;
            }
            let word = &line[i..end];
            if word.starts_with(|c: char| c.is_ascii_alphabetic()) {
                return Some(word);
            }
            continue;
        }
        i -= 1;
    }
    None
}

const fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::{called_function, nearest_command_word};

    #[test]
    fn finds_the_function_the_array_is_for() {
        let at = |source: &str| {
            let offset = source.find('|').expect("has a cursor");
            called_function(&source.replace('|', ""), offset).map(ToString::to_string)
        };
        let name = Some("ace_example_fnc_name".to_string());
        assert_eq!(at("[player, |] call ace_example_fnc_name;"), name);
        assert_eq!(at("[|player, [1, 2]] spawn ace_example_fnc_name;"), name);
        assert_eq!(at("[\n  player,\n  |\n] call ace_example_fnc_name;"), name);
        // the argument of a command in the array
        assert_eq!(at("[getPos |player] call ace_example_fnc_name;"), None);
        // another array
        assert_eq!(at("[player, [|]] call ace_example_fnc_name;"), None);
        assert_eq!(at("hint |; [player] call ace_example_fnc_name;"), None);
        assert_eq!(at("[1, |] select 0"), None);
        assert_eq!(at("[1, |"), None);
    }

    #[test]
    fn finds_word_immediately_before_cursor() {
        assert_eq!(nearest_command_word("hint"), Some("hint"));
        assert_eq!(nearest_command_word("_unit setDamage"), Some("setDamage"));
    }

    #[test]
    fn skips_numbers_and_strings_while_scanning_back() {
        assert_eq!(
            nearest_command_word("_unit setDamage 0.5"),
            Some("setDamage")
        );
        assert_eq!(nearest_command_word("hint \"hello world\""), Some("hint"));
    }

    #[test]
    fn empty_line_has_no_word() {
        assert_eq!(nearest_command_word(""), None);
        assert_eq!(nearest_command_word("   "), None);
    }

    /// Regression: signature help shouldn't bleed into the next statement.
    #[test]
    fn stops_at_statement_and_block_boundaries() {
        assert_eq!(nearest_command_word("hint \"a\"; "), None);
        assert_eq!(nearest_command_word("if (true) then { "), None);
        assert_eq!(nearest_command_word("};"), None);
    }
}
