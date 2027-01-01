#![allow(clippy::result_large_err)]

pub mod code_strings;
pub mod codes;
pub mod database;
pub mod lexer;

use std::ops::Range;
use std::sync::Arc;

use self::database::{Database, is_special_command};
use self::lexer::{Control, Operator, Token};
use crate::analyze::inspector;
use crate::{BinaryCommand, Expression, NularCommand, Statement, Statements, UnaryCommand};

use chumsky::{input::ValueInput, prelude::*};
use hemtt_workspace::reporting::{Code, Processed};

/// Parses a SQF string into a list of statements.
///
/// # Errors
/// [`ParserError::LexingError`] if the input string contains invalid tokens.
/// [`ParserError::ParsingError`] if the input string contains invalid syntax.
pub fn run(database: &Database, processed: &Processed) -> Result<Statements, ParserError> {
    let mut tokens = self::lexer::run(processed.as_str(), processed.char_index()).map_err(|e| {
        let mut errors: Vec<Arc<dyn Code>> = Vec::new();
        for e in e {
            errors.push(Arc::new(codes::spe1_invalid_token::InvalidToken::new(
                e.span().clone(),
                processed,
            )));
        }
        ParserError::LexingError(errors)
    })?;
    self::lexer::strip_comments(&mut tokens);
    self::lexer::strip_noop(&mut tokens);
    let mut statements = run_for_tokens(database, processed, &tokens).map_err(|e| {
        let mut errors: Vec<Arc<dyn Code>> = Vec::new();
        for e in e {
            errors.push(Arc::new(codes::spe2_unparseable::UnparseableSyntax::new(
                e.span().clone(),
                processed,
            )));
        }
        ParserError::ParsingError(errors)
    })?;
    statements.source = processed.as_str().into();
    statements.code_strings = code_strings::find(&statements, database, processed);
    (statements.issues, statements.calls) =
        inspector::run_processed(&statements, processed, database);
    Ok(statements)
}

/// An error of the parser, the span is in characters of the output of the preprocessor
pub type Error<'src> = Rich<'src, Token, Range<usize>>;
type Extra<'src> = extra::Err<Error<'src>>;

/// Tokens with the span they have in the output of the preprocessor
trait Input<'src>: ValueInput<'src, Token = Token, Span = Range<usize>> {}
impl<'src, I: ValueInput<'src, Token = Token, Span = Range<usize>>> Input<'src> for I {}

/// Parses a list of tokens into a list of statements.
///
/// # Errors
/// [`ParserError::ParsingError`] if the input string contains invalid syntax.
pub fn run_for_tokens<'src>(
    database: &Database,
    processed: &Processed,
    tokens: &'src [(Token, Range<usize>)],
) -> Result<Statements, Vec<Error<'src>>> {
    let end = processed.output_chars();
    let mut statements = statements(database, processed)
        .then_ignore(chumsky::prelude::end())
        .parse(chumsky::input::Input::split_token_span(tokens, end..end))
        .into_result()?;
    if tokens.is_empty() {
        statements.span = end..end + 1;
    }
    Ok(statements)
}

fn statements<'src, 'a, I: Input<'src>>(
    database: &'a Database,
    processed: &'a Processed,
) -> impl Parser<'src, I, Statements, Extra<'src>> + 'a
where
    'src: 'a,
{
    recursive(|statements| {
        let expression = recursive(|expression| {
            let value = select! {
                Token::Number(number) = e => Expression::Number(number, e.span()),
                Token::String(string, wrapper) = e => Expression::String(string, e.span(), wrapper),
                // i know you can *technically* redefine true and false to be something else in SQF,
                // so this isn't *technically* correct, but if you're doing evil things like that,
                // you don't deserve parity
                Token::Identifier(id) = e if id.eq_ignore_ascii_case("true") => Expression::Boolean(true, e.span()),
                Token::Identifier(id) = e if id.eq_ignore_ascii_case("false") => Expression::Boolean(false, e.span()),
                Token::Identifier(id) = e if database.has_nular_command(&id) => {
                    Expression::NularCommand(NularCommand { name: id }, e.span())
                },
            };

            let array_open = just(Token::Control(Control::SquareBracketOpen));
            let array_close = just(Token::Control(Control::SquareBracketClose));
            let array = expression
                .clone()
                .separated_by(just(Token::Control(Control::Separator)))
                .collect::<Vec<_>>()
                .map_with(|elements, extra| (elements, extra.span()))
                .then_with_close(array_open, array_close)
                .map(|((elements, span), close)| {
                    let span = if elements.is_empty() { close } else { span };
                    Expression::Array(elements, span)
                });

            let paren_open = just(Token::Control(Control::RoundBracketOpen));
            let paren_close = just(Token::Control(Control::RoundBracketClose));
            let parenthesized = expression.clone().delimited_by(paren_open, paren_close);

            let code_block_open = just(Token::Control(Control::CurlyBracketOpen));
            let code_block_close = just(Token::Control(Control::CurlyBracketClose));
            let code_block = statements
                .then_with_close(code_block_open, code_block_close)
                .map(|(mut statements, close): (Statements, _)| {
                    if statements.content.is_empty() {
                        // only a position for diagnostics, the source stays empty
                        statements.span = close;
                    }
                    Expression::Code(statements)
                });

            let variable =
                variable(database).map_with(|name, extra| Expression::Variable(name, extra.span()));
            let base = choice((value, array, parenthesized, code_block, variable));

            // Precedence 10 (Unary commands)
            let base = unary_command(database)
                .map_with(|command, extra| (command, extra.span()))
                .repeated()
                .foldr(base, |(unary_command, span), expression| {
                    Expression::UnaryCommand(unary_command, Box::new(expression), span)
                });

            // Precedence 9 (Select)
            let base = apply_binary_command(base.boxed(), {
                just(Token::Operator(Operator::Select)).to(BinaryCommand::Select)
            });

            // Precedence 8 (Exponent)
            let base = apply_binary_command(base.boxed(), {
                just(Token::Operator(Operator::Exp)).to(BinaryCommand::Exp)
            });

            // Precedence 7 (Multiply, Divide, Remainder, Modulo, ATAN2)
            let base = apply_binary_command(
                base.boxed(),
                select! {
                    Token::Operator(Operator::Mul) => BinaryCommand::Mul,
                    Token::Operator(Operator::Div) => BinaryCommand::Div,
                    Token::Operator(Operator::Rem) => BinaryCommand::Rem,
                    Token::Identifier(id) if id.eq_ignore_ascii_case("mod") => BinaryCommand::Mod,
                    Token::Identifier(id) if id.eq_ignore_ascii_case("atan2") => BinaryCommand::Atan2
                },
            );

            // Precedence 6 (Add, Subtract, Max, Min)
            let base = apply_binary_command(
                base.boxed(),
                select! {
                    Token::Operator(Operator::Add) => BinaryCommand::Add,
                    Token::Operator(Operator::Sub) => BinaryCommand::Sub,
                    Token::Identifier(id) if id.eq_ignore_ascii_case("max") => BinaryCommand::Max,
                    Token::Identifier(id) if id.eq_ignore_ascii_case("min") => BinaryCommand::Min
                },
            );

            // Precedence 5 (Else)
            let base =
                apply_binary_command(base.boxed(), { keyword("else").to(BinaryCommand::Else) });

            // Precedence 4 (All other binary operators)
            let base = apply_binary_command(base.boxed(), binary_command(database));

            // Precedence 3 (Equals, Not Equals, Greater, Less, GreaterEquals, LessEquals, Config Path)
            let base = apply_binary_command(
                base.boxed(),
                select! {
                    Token::Operator(Operator::Eq) => BinaryCommand::Eq,
                    Token::Operator(Operator::NotEq) => BinaryCommand::NotEq,
                    Token::Operator(Operator::Greater) => BinaryCommand::Greater,
                    Token::Operator(Operator::Less) => BinaryCommand::Less,
                    Token::Operator(Operator::GreaterEq) => BinaryCommand::GreaterEq,
                    Token::Operator(Operator::LessEq) => BinaryCommand::LessEq,
                    Token::Operator(Operator::ConfigPath) => BinaryCommand::ConfigPath
                },
            );

            // Precedence 2 (And)
            let base = apply_binary_command(
                base.boxed(),
                select! {
                    Token::Operator(Operator::And) => BinaryCommand::And,
                    Token::Identifier(id) if id.eq_ignore_ascii_case("and") => BinaryCommand::And
                },
            );

            // Precedence 1 (Or)
            apply_binary_command(
                base.boxed(),
                select! {
                    Token::Operator(Operator::Or) => BinaryCommand::Or,
                    Token::Identifier(id) if id.eq_ignore_ascii_case("or") => BinaryCommand::Or
                },
            )
        });

        // assignment without terminator, optionally including `private`
        let assignment = variable(database)
            .then_ignore(just(Token::Operator(Operator::Assign)))
            .then(expression.clone());
        let assignment = keyword("private")
            .or_not()
            .map(|v| v.is_some())
            .then(assignment)
            .map_with(|(local, (variable, expression)), extra| {
                let span = extra.span();
                if local {
                    Statement::AssignLocal(variable, expression, span)
                } else {
                    Statement::AssignGlobal(variable, expression, span)
                }
            });
        assignment
            .or(expression
                .map_with(|expression, extra| Statement::Expression(expression, extra.span())))
            .separated_by(just(Token::Control(Control::Terminator)))
            .allow_trailing()
            .collect::<Vec<_>>()
            .map_with(|content, extra| {
                // the span of nothing is not usable, what is around it decides where it is
                let span = if content.is_empty() {
                    0..0
                } else {
                    extra.span()
                };
                Statements {
                    source: if content.is_empty() {
                        "".into()
                    } else {
                        processed.extract(&span)
                    },
                    span,
                    content,
                    issues: vec![],
                    calls: vec![],
                    code_strings: vec![],
                }
            })
    })
}

/// Between brackets, with the span of the closing one
///
/// It is where something empty is, there is no token that could have the span otherwise.
trait ThenWithClose<'src, I: Input<'src>, O>: Parser<'src, I, O, Extra<'src>> + Sized {
    fn then_with_close(
        self,
        open: impl Parser<'src, I, Token, Extra<'src>> + Clone,
        close: impl Parser<'src, I, Token, Extra<'src>> + Clone,
    ) -> impl Parser<'src, I, (O, Range<usize>), Extra<'src>> + Clone
    where
        Self: Clone,
    {
        open.ignore_then(self)
            .then(close.map_with(|_, extra| extra.span()))
    }
}
impl<'src, I: Input<'src>, O, P: Parser<'src, I, O, Extra<'src>>> ThenWithClose<'src, I, O> for P {}

fn apply_binary_command<'src, I: Input<'src>>(
    base: impl Parser<'src, I, Expression, Extra<'src>> + Clone,
    command: impl Parser<'src, I, BinaryCommand, Extra<'src>> + Clone,
) -> impl Parser<'src, I, Expression, Extra<'src>> + Clone {
    let command = command.map_with(|command, extra| (command, extra.span()));
    base.clone().foldl(
        command.then(base).repeated(),
        |left, ((command, span), right)| {
            Expression::BinaryCommand(command, Box::new(left), Box::new(right), span)
        },
    )
}

/// Matches unary commands, including special ones
fn unary_command<'src, 'a, I: Input<'src>>(
    database: &'a Database,
) -> impl Parser<'src, I, UnaryCommand, Extra<'src>> + Clone + 'a
where
    'src: 'a,
{
    select! {
        Token::Operator(Operator::Add) => UnaryCommand::Plus,
        Token::Operator(Operator::Sub) => UnaryCommand::Minus,
        Token::Operator(Operator::Not) => UnaryCommand::Not,
        Token::Identifier(id) if database.has_unary_command(&id) => UnaryCommand::Named(id)
    }
}

/// Matches binary commands, not including special ones
fn binary_command<'src, 'a, I: Input<'src>>(
    database: &'a Database,
) -> impl Parser<'src, I, BinaryCommand, Extra<'src>> + Clone + 'a
where
    'src: 'a,
{
    select! {
        Token::Operator(Operator::Associate) => BinaryCommand::Associate,
        Token::Identifier(id) if database.has_binary_command(&id) => BinaryCommand::Named(id)
    }
}

/// Matches any identifier that is a valid variable name (any that is not considered a command name)
fn variable<'src, 'a, I: Input<'src>>(
    database: &'a Database,
) -> impl Parser<'src, I, String, Extra<'src>> + Clone + 'a
where
    'src: 'a,
{
    select!(Token::Identifier(id) if !database.has_command(&id) && !is_special_command(&id) => id)
}

/// Matches a specific keyword identifier
fn keyword<'src, I: Input<'src>>(
    name: &'static str,
) -> impl Parser<'src, I, (), Extra<'src>> + Clone {
    select!(Token::Identifier(id) if id.eq_ignore_ascii_case(name) => ())
}

#[allow(clippy::module_name_repetitions)]
#[derive(Debug, thiserror::Error)]
pub enum ParserError {
    #[error("lexing error {0:?}")]
    LexingError(Vec<Arc<dyn Code>>),
    #[error("parsing error")]
    ParsingError(Vec<Arc<dyn Code>>),
}

impl ParserError {
    #[must_use]
    pub fn codes(&self) -> &[Arc<dyn Code>] {
        match self {
            Self::ParsingError(codes) | Self::LexingError(codes) => codes,
        }
    }
}

#[cfg(test)]
mod tests {
    use hemtt_common::config::{PDriveOption, PreprocessorOptions};
    use hemtt_preprocessor::Processor;
    use hemtt_workspace::{Workspace, reporting::Processed};

    use super::{ParserError, database::Database, run};
    use crate::{Expression, Statement, Statements};

    fn parse(source: &str) -> (Processed, Result<Statements, ParserError>) {
        let file = Workspace::builder()
            .memory()
            .finish(None, false, &PDriveOption::Disallow)
            .expect("workspace")
            .join("test.sqf")
            .expect("join");
        file.create_file()
            .expect("create")
            .write_all(source.as_bytes())
            .expect("write");
        let processed = Processor::run(&file, &PreprocessorOptions::default())
            .map_err(|(_, e)| e)
            .expect("preprocesses");
        let statements = run(&Database::a3(false), &processed);
        (processed, statements)
    }

    #[test]
    fn spans_are_in_characters() {
        let (processed, statements) = parse("a = \"日本語 🍌\"; b = 'ð'; hint c;");
        let statements = statements.expect("parses");
        let sources = statements
            .content()
            .iter()
            .map(|statement| processed.extract(statement.span()).to_string())
            .collect::<Vec<_>>();
        assert_eq!(sources, ["a = \"日本語 🍌\"", "b = 'ð'", "hint c"]);
    }

    #[test]
    fn only_ascii_names() {
        for source in ["ð = 1;", "hint 1a;", "\"a\"\"b\" 'c'd;"] {
            assert!(
                matches!(parse(source).1, Err(ParserError::LexingError(_))),
                "{source}"
            );
        }
    }

    #[test]
    fn empty_code_and_arrays_are_at_their_closing_bracket() {
        for source in ["x = { };", "x = {;; };", "x = [ ];"] {
            let (processed, statements) = parse(source);
            let statements = statements.expect("parses");
            let [Statement::AssignGlobal(_, value, _)] = statements.content() else {
                panic!("{source}");
            };
            let span = match value {
                Expression::Code(code) => {
                    // everything that could have been in it is before the bracket
                    let block = code.block_span(&processed);
                    let (start, end) = (source.find('{'), source.find('}'));
                    assert_eq!(Some(block.start - 1), start, "{source}");
                    assert_eq!(Some(block.end), end, "{source}");
                    code.span()
                }
                Expression::Array(_, span) => span,
                _ => panic!("{source}"),
            };
            assert_eq!(*span, source.len() - 2..source.len() - 1, "{source}");
        }
    }

    #[test]
    fn empty_code_has_no_source() {
        for (source, expected) in [
            ("x = {};", "{}"),
            ("x = { };", "{}"),
            ("x = {;; };", "{}"),
            ("x = [1, {}];", "[1,{}]"),
        ] {
            let statements = parse(source).1.expect("parses");
            let [Statement::AssignGlobal(_, value, _)] = statements.content() else {
                panic!("{source}");
            };
            assert_eq!(value.source(false), expected, "{source}");
        }
    }

    #[test]
    fn error_at_the_end_has_a_place() {
        for source in ["hint", "x = \"ð\"; hint", "x = {"] {
            let Err(ParserError::ParsingError(errors)) = parse(source).1 else {
                panic!("{source}");
            };
            assert_eq!(errors.len(), 1, "{source}");
            assert!(errors[0].diagnostic().is_some(), "{source}");
        }
    }

    #[test]
    fn nothing() {
        for source in ["", "  \n", "// comment", ";;"] {
            let statements = parse(source).1.expect("parses");
            assert!(statements.content().is_empty(), "{source:?}");
        }
    }
}
