use std::ops::Range;
use std::sync::Arc;

use chumsky::{
    input::{SliceInput, StrInput},
    prelude::*,
    text::ascii::ident,
};
use hemtt_workspace::reporting::CharIndex;

use crate::StringWrapper;

pub type Tokens = Vec<(Token, Range<usize>)>;

pub fn strip_comments(tokens: &mut Tokens) {
    tokens.retain(|(token, _)| !matches!(token, Token::Comment(..)));
}

pub fn strip_noop(tokens: &mut Tokens) {
    let mut last_flag_delete = true;
    tokens.retain(|(token, _)| {
        let delete = matches!(token, Token::Control(Control::Terminator)) && last_flag_delete;
        last_flag_delete = matches!(
            token,
            Token::Control(Control::Terminator | Control::CurlyBracketOpen)
        );
        !delete
    });
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Token {
    /// Single-line or multi-line comment.
    /// Contains the entire contents of the comment.
    Comment(String),
    /// A pre-processor macro.
    Macro(String, String),
    /// An operator.
    Operator(Operator),
    /// A special control character.
    Control(Control),
    /// A scalar number literal.
    Number(crate::Scalar<f32>),
    /// An identifier, keyword, or command.
    Identifier(String),
    /// A string literal.
    String(Arc<str>, StringWrapper),
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Control {
    Terminator,
    Separator,
    SquareBracketOpen,
    SquareBracketClose,
    RoundBracketOpen,
    RoundBracketClose,
    CurlyBracketOpen,
    CurlyBracketClose,
}

impl Control {
    #[must_use]
    pub const fn to_str(self) -> &'static str {
        match self {
            Self::Terminator => ";",
            Self::Separator => ",",
            Self::SquareBracketOpen => "[",
            Self::SquareBracketClose => "]",
            Self::RoundBracketOpen => "(",
            Self::RoundBracketClose => ")",
            Self::CurlyBracketOpen => "{",
            Self::CurlyBracketClose => "}",
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operator {
    Not,
    Or,
    And,
    Eq,
    NotEq,
    Greater,
    Less,
    GreaterEq,
    LessEq,
    ConfigPath,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Exp,
    /// Equals `=`
    Assign,
    /// Colon `:`
    Associate,
    /// Pound sign `#`
    Select,
}

impl Operator {
    #[must_use]
    pub const fn to_str(self) -> &'static str {
        match self {
            Self::And => "&&",
            Self::Or => "||",
            Self::Eq => "==",
            Self::NotEq => "!=",
            Self::ConfigPath => ">>",
            Self::GreaterEq => ">=",
            Self::LessEq => "<=",
            Self::Greater => ">",
            Self::Less => "<",
            Self::Not => "!",
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Rem => "%",
            Self::Exp => "^",
            Self::Assign => "=",
            Self::Associate => ":",
            Self::Select => "#",
        }
    }
}

/// An error of the lexer, the span is in characters
pub type Error<'src> = Rich<'src, char, Range<usize>>;
type Extra<'src> = extra::Err<Error<'src>>;

/// Text with spans in characters
///
/// Spans in the output of the preprocessor are too, so what is known about the code there can be
/// looked up with the span of a token, and of everything that is parsed from the tokens.
trait Source<'src>:
    StrInput<'src>
    + Input<'src, Token = char, Span = Range<usize>>
    + SliceInput<'src, Slice = &'src str>
{
}
impl<'src, I> Source<'src> for I where
    I: StrInput<'src>
        + Input<'src, Token = char, Span = Range<usize>>
        + SliceInput<'src, Slice = &'src str>
{
}

/// Lexes a raw SQF file into a token list, to be passed onto the parser stage.
///
/// The index is the one of the input, [`Processed`](hemtt_workspace::reporting::Processed) has it.
///
/// # Errors
/// If the input contains something that is not a token
pub fn run<'src>(input: &'src str, index: &'src CharIndex) -> Result<Tokens, Vec<Error<'src>>> {
    lexer()
        .parse(input.map_span(|span: SimpleSpan| index.to_chars(span.into_range())))
        .into_result()
}

fn lexer<'src, I: Source<'src>>() -> impl Parser<'src, I, Tokens, Extra<'src>> {
    end().padded().map(|()| vec![]).or(comment()
        .or(base())
        .map_with(|token, extra| (token, extra.span()))
        .padded()
        .repeated()
        .collect()
        .then_ignore(end()))
}

fn base<'src, I: Source<'src>>() -> impl Parser<'src, I, Token, Extra<'src>> {
    let number = number().map(Token::Number);
    let identifier = ident().map(|name: &str| Token::Identifier(name.to_string()));
    let string_single = string('\'').map(|s| Token::String(s.into(), StringWrapper::SingleQuote));
    let string_double = string('"').map(|s| Token::String(s.into(), StringWrapper::DoubleQuote));

    // a constant (ident, number or string) must not be immediately followed
    // by another constant (without whitespace), or something is wrong
    let constant = choice((number, identifier, string_single, string_double)).boxed();
    let not_constant = constant.clone().not();

    choice((
        operator().map(Token::Operator),
        control().map(Token::Control),
        constant.then_ignore(not_constant),
    ))
}

/// Captures comments
fn comment<'src, I: Source<'src>>() -> impl Parser<'src, I, Token, Extra<'src>> {
    let multi_line = just("/*")
        .then(any().and_is(just("*/").not()).repeated())
        .then(just("*/"))
        .to_slice();
    let single_line = just("//")
        .then(any().and_is(newline().not()).repeated())
        .to_slice();
    choice((multi_line, single_line)).map(|comment: &str| Token::Comment(comment.to_string()))
}

fn newline<'src, I: Source<'src>>() -> impl Parser<'src, I, (), Extra<'src>> + Clone {
    just("\r\n").or(just("\n")).ignored()
}

#[allow(clippy::cast_precision_loss)]
fn number<'src, I: Source<'src>>() -> impl Parser<'src, I, crate::Scalar<f32>, Extra<'src>> {
    choice((
        number_float_exponent(),
        number_float_basic(),
        number_hex().map(|value| value as f32),
        number_int().map(|value| value as f32),
    ))
    .map(crate::Scalar)
}

fn number_hex<'src, I: Source<'src>>() -> impl Parser<'src, I, u64, Extra<'src>> {
    just("$")
        .or(just("0x"))
        .ignore_then(
            any()
                .filter(char::is_ascii_hexdigit)
                .repeated()
                .at_least(1)
                .to_slice(),
        )
        .try_map(|digits, span| u64::from_str_radix(digits, 16).map_err(|e| invalid(&e, span)))
}

fn number_int<'src, I: Source<'src>>() -> impl Parser<'src, I, u64, Extra<'src>> {
    number_digits()
        .to_slice()
        .try_map(|digits: &str, span| digits.parse().map_err(|e| invalid(&e, span)))
}

fn number_float_exponent<'src, I: Source<'src>>() -> impl Parser<'src, I, f32, Extra<'src>> {
    number_digits()
        .then(just('.'))
        .or_not()
        .then(number_digits())
        .then(one_of("eE"))
        .then(one_of("-+").or_not())
        .then(number_digits())
        .to_slice()
        .try_map(|number: &str, span| number.parse().map_err(|e| invalid(&e, span)))
}

fn number_float_basic<'src, I: Source<'src>>() -> impl Parser<'src, I, f32, Extra<'src>> {
    number_digits()
        .or_not()
        .then(just('.'))
        .then(number_digits())
        .to_slice()
        .try_map(|number: &str, span| number.parse().map_err(|e| invalid(&e, span)))
}

fn number_digits<'src, I: Source<'src>>() -> impl Parser<'src, I, (), Extra<'src>> {
    any().filter(char::is_ascii_digit).repeated().at_least(1)
}

fn string<'src, I: Source<'src>>(delimiter: char) -> impl Parser<'src, I, String, Extra<'src>> {
    none_of(delimiter)
        .or(just([delimiter; 2]).to(delimiter))
        .repeated()
        .collect()
        .delimited_by(just(delimiter), just(delimiter))
}

fn operator<'src, I: Source<'src>>() -> impl Parser<'src, I, Operator, Extra<'src>> {
    choice((
        just("&&").to(Operator::And),
        just("||").to(Operator::Or),
        just("==").to(Operator::Eq),
        just("!=").to(Operator::NotEq),
        just(">>").to(Operator::ConfigPath),
        just(">=").to(Operator::GreaterEq),
        just("<=").to(Operator::LessEq),
        just(">").to(Operator::Greater),
        just("<").to(Operator::Less),
        just("!").to(Operator::Not),
        just("+").to(Operator::Add),
        just("-").to(Operator::Sub),
        just("*").to(Operator::Mul),
        just("/").to(Operator::Div),
        just("%").to(Operator::Rem),
        just("^").to(Operator::Exp),
        just("=").to(Operator::Assign),
        just(":").to(Operator::Associate),
        just("#").to(Operator::Select),
    ))
}

fn control<'src, I: Source<'src>>() -> impl Parser<'src, I, Control, Extra<'src>> {
    choice((
        just(";").to(Control::Terminator),
        just(",").to(Control::Separator),
        just("[").to(Control::SquareBracketOpen),
        just("]").to(Control::SquareBracketClose),
        just("(").to(Control::RoundBracketOpen),
        just(")").to(Control::RoundBracketClose),
        just("{").to(Control::CurlyBracketOpen),
        just("}").to(Control::CurlyBracketClose),
    ))
}

fn invalid<'src>(error: &impl ToString, span: Range<usize>) -> Error<'src> {
    Rich::custom(span, error.to_string())
}
