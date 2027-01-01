use std::ops::Range;

use chumsky::prelude::*;

use crate::{Expression, Number, Value};

use super::{Extra, Source};

pub fn value<'src, I: Source<'src>>() -> impl Parser<'src, I, Value, Extra<'src>> + Clone {
    choice((
        eval().map(Value::Expression),
        super::array::array(false).map(Value::UnexpectedArray),
        super::str::string('"').map(Value::Str),
        math().map(Value::Number),
        super::number::number().map(Value::Number),
    ))
}

/// What could not be parsed as a value, up to one of the characters in `stop`
pub fn invalid<'src, I: Source<'src>>(
    stop: &'static str,
) -> impl Parser<'src, I, Value, Extra<'src>> + Clone {
    none_of(stop)
        .repeated()
        .map_with(|(), extra| {
            let span: Range<usize> = extra.span();
            // when there is nothing, it is where the value should have been
            Value::Invalid(span.start..span.end.max(span.start + 1))
        })
        .then_ignore(one_of(stop).rewind())
}

#[derive(Debug, Clone)]
enum Token {
    Number(String),
    Op(char),
    Identifier(String),
}

impl std::fmt::Display for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(n) => write!(f, "{n}"),
            Self::Op(op) => write!(f, "{op}"),
            Self::Identifier(id) => write!(f, "{id}"),
        }
    }
}

pub fn math<'src, I: Source<'src>>() -> impl Parser<'src, I, Number, Extra<'src>> + Clone {
    choice((
        one_of("-+*/%^()").map(Token::Op),
        any()
            .filter(char::is_ascii_alphabetic)
            .repeated()
            .at_least(1)
            .to_slice()
            .map(|name: &str| Token::Identifier(name.to_string())),
        super::number::number().map(|n| Token::Number(n.to_string())),
    ))
    .padded()
    .repeated()
    .at_least(2)
    .collect::<Vec<_>>()
    .try_map(|tokens, span| {
        // contains at least one non-digit token, so we can assume it's a math expression
        if tokens.iter().all(|t| matches!(t, Token::Number(_))) {
            return Err(Rich::custom(
                span,
                "Math expression must contain at least one operator or identifier",
            ));
        }
        let expr = tokens
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<String>();
        Number::try_evaluation(&expr, span.clone())
            .ok_or_else(|| Rich::custom(span, format!("{expr} is not a valid math expression")))
    })
}

pub fn eval<'src, I: Source<'src>>() -> impl Parser<'src, I, Expression, Extra<'src>> + Clone {
    let brackets = recursive(|brackets| {
        brackets
            .or(none_of("()").repeated().at_least(1))
            .repeated()
            .at_least(1)
            .delimited_by(just('('), just(')'))
    });
    just("__EVAL")
        .ignore_then(brackets.to_slice())
        .map_with(|code: &str, extra| Expression {
            value: code[1..code.len() - 1].to_string(),
            span: extra.span(),
        })
}

#[cfg(test)]
mod tests {
    use crate::{Number, Str, Value, parse::testing::parse};

    use super::*;

    #[test]
    fn str() {
        assert_eq!(
            parse(value(), "\"\""),
            Ok(Value::Str(Str {
                value: String::new(),
                span: 0..2
            }))
        );
        assert_eq!(
            parse(value(), "\"abc\""),
            Ok(Value::Str(Str {
                value: "abc".to_string(),
                span: 0..5
            }))
        );
        assert_eq!(
            parse(value(), "\"abc\"\"def\"\"\""),
            Ok(Value::Str(Str {
                value: "abc\"def\"".to_string(),
                span: 0..12
            }))
        );
        assert_eq!(
            parse(value(), "\"abc\ndef\""),
            Ok(Value::Str(Str {
                value: "abc\ndef".to_string(),
                span: 0..9
            }))
        );
    }

    #[test]
    fn eval() {
        assert_eq!(
            parse(super::eval(), "__EVAL(1 + 2)"),
            Ok(Expression {
                value: "1 + 2".to_string(),
                span: 0..13
            })
        );
        assert_eq!(
            parse(super::eval(), "__EVAL(2 * (1 + 1))"),
            Ok(Expression {
                value: "2 * (1 + 1)".to_string(),
                span: 0..19
            })
        );
    }

    #[test]
    fn number() {
        assert_eq!(
            parse(value(), "123"),
            Ok(Value::Number(Number::Int32 {
                value: 123,
                span: 0..3
            }))
        );
        assert_eq!(
            parse(value(), "123.456"),
            Ok(Value::Number(Number::Float32 {
                value: 123.456,
                span: 0..7
            }))
        );
        assert_eq!(
            parse(value(), "123.456e-7"),
            Ok(Value::Number(Number::Float32 {
                value: 0.000_012_345_6,
                span: 0..10
            }))
        );
        assert_eq!(
            parse(value(), "123.456e+7"),
            Ok(Value::Number(Number::Float32 {
                value: 1_234_560_000.0,
                span: 0..10
            }))
        );
        assert_eq!(
            parse(value(), "123.456e7"),
            Ok(Value::Number(Number::Float32 {
                value: 1_234_560_000.0,
                span: 0..9
            }))
        );
        assert_eq!(
            parse(value(), "123.456e+"),
            Ok(Value::Number(Number::Float32 {
                value: 123.456,
                span: 0..7
            }))
        );
        assert_eq!(
            parse(value(), "123.456e-"),
            Ok(Value::Number(Number::Float32 {
                value: 123.456,
                span: 0..7
            }))
        );
        assert_eq!(
            parse(value(), "123.456e"),
            Ok(Value::Number(Number::Float32 {
                value: 123.456,
                span: 0..7
            }))
        );
        assert_eq!(
            parse(value(), "123.456e+abc"),
            Ok(Value::Number(Number::Float32 {
                value: 123.456,
                span: 0..7
            }))
        );
        assert_eq!(
            parse(value(), "123.456e-abc"),
            Ok(Value::Number(Number::Float32 {
                value: 123.456,
                span: 0..7
            }))
        );
        assert_eq!(
            parse(value(), "123.456eabc"),
            Ok(Value::Number(Number::Float32 {
                value: 123.456,
                span: 0..7
            }))
        );
    }

    #[test]
    fn math() {
        assert_eq!(
            parse(value(), "1 + 2"),
            Ok(Value::Number(Number::Int32 {
                value: 3,
                span: 0..5
            }))
        );
        assert_eq!(
            parse(value(), "1 - 2"),
            Ok(Value::Number(Number::Int32 {
                value: -1,
                span: 0..5
            }))
        );
        assert_eq!(
            parse(value(), "1 * 2"),
            Ok(Value::Number(Number::Int32 {
                value: 2,
                span: 0..5
            }))
        );
        assert_eq!(
            parse(value(), "1 / 2"),
            Ok(Value::Number(Number::Float32 {
                value: 0.5,
                span: 0..5
            }))
        );
        assert_eq!(
            parse(value(), "1 % 2"),
            Ok(Value::Number(Number::Int32 {
                value: 1,
                span: 0..5
            }))
        );
        assert_eq!(
            parse(value(), "1 ^ 2"),
            Ok(Value::Number(Number::Int32 {
                value: 1,
                span: 0..5
            }))
        );
        assert_eq!(
            parse(value(), "1 + 2 * 3"),
            Ok(Value::Number(Number::Int32 {
                value: 7,
                span: 0..9
            }))
        );
        assert_eq!(
            parse(value(), "(1 + 2) * 3"),
            Ok(Value::Number(Number::Int32 {
                value: 9,
                span: 0..11
            }))
        );
        assert_eq!(
            parse(value(), "1 + 2 * 3 + 4"),
            Ok(Value::Number(Number::Int32 {
                value: 11,
                span: 0..13
            }))
        );
        assert_eq!(
            parse(value(), "1 + 2 * (3 + 4)"),
            Ok(Value::Number(Number::Int32 {
                value: 15,
                span: 0..15
            }))
        );
        assert_eq!(
            parse(value(), "2 ^ 3"),
            Ok(Value::Number(Number::Int32 {
                value: 8,
                span: 0..5
            }))
        );
        assert_eq!(
            parse(value(), "10 % 3"),
            Ok(Value::Number(Number::Int32 {
                value: 1,
                span: 0..6
            }))
        );
        assert_eq!(
            parse(value(), "10 % 3 + 2"),
            Ok(Value::Number(Number::Int32 {
                value: 3,
                span: 0..10
            }))
        );
        assert_eq!(
            parse(value(), "-0.01*0.5"),
            Ok(Value::Number(Number::Float32 {
                value: -0.005,
                span: 0..9
            }))
        );
        assert_eq!(
            parse(value(), "-(0.01*0.5)"),
            Ok(Value::Number(Number::Float32 {
                value: -0.005,
                span: 0..11
            }))
        );
        assert_eq!(
            parse(value(), "(-0.01)"),
            Ok(Value::Number(Number::Float32 {
                value: -0.01,
                span: 0..7
            }))
        );
        assert_eq!(
            parse(value(), "1-2-3"),
            Ok(Value::Number(Number::Int32 {
                value: -4,
                span: 0..5
            }))
        );
        assert_eq!(
            parse(value(), "1 - 2 - 3"),
            Ok(Value::Number(Number::Int32 {
                value: -4,
                span: 0..9
            }))
        );
    }

    #[test]
    fn math_functions() {
        assert_eq!(
            parse(super::math(), "rad(180)"),
            Ok(Number::Float32 {
                value: std::f64::consts::PI as f32,
                span: 0..8
            })
        );
        assert_eq!(
            parse(super::math(), "rad 180"),
            Ok(Number::Float32 {
                value: std::f64::consts::PI as f32,
                span: 0..7
            })
        );
    }

    #[test]
    fn not_math() {
        // Incomplete math expression - trailing operator
        assert!(parse(value().padded().then_ignore(end()), "1 + 2 +").is_err(),);

        // Leading operator without operand
        assert!(parse(value().padded().then_ignore(end()), "+ 1 + 2").is_err(),);

        // Double operators
        assert!(parse(value().padded().then_ignore(end()), "1 + + 2").is_err(),);

        // Unmatched parentheses
        assert!(parse(value().padded().then_ignore(end()), "(1 + 2").is_err(),);
        assert!(parse(value().padded().then_ignore(end()), "1 + 2)").is_err(),);

        // Invalid function
        assert!(parse(value().padded().then_ignore(end()), "foo(123)").is_err(),);

        // Just an identifier
        assert!(parse(value().padded().then_ignore(end()), "xyz").is_err(),);
    }
}
