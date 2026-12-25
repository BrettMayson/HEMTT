use std::ops::Range;

use chumsky::prelude::*;

use crate::Number;

use super::{Error, Extra, Source};

pub fn number<'src, I: Source<'src>>() -> impl Parser<'src, I, Number, Extra<'src>> + Clone {
    let integer = |value: i64, span| {
        i32::try_from(value).map_or_else(
            |_| Number::Int64 {
                value,
                span: Range::clone(&span),
            },
            |value| Number::Int32 {
                value,
                span: Range::clone(&span),
            },
        )
    };
    just('-')
        .or_not()
        .then(choice((
            number_float_exponent().map_with(|value, extra| Number::Float32 {
                value,
                span: extra.span(),
            }),
            number_float_basic().map_with(|value, extra| Number::Float32 {
                value,
                span: extra.span(),
            }),
            number_hex().map_with(move |value, extra| integer(value, extra.span())),
            number_int().map_with(move |value, extra| integer(value, extra.span())),
        )))
        .map_with(|(sign, value), extra| match sign {
            Some(_) => value.negate(extra.span()),
            None => value,
        })
        .labelled("number")
}

fn number_hex<'src, I: Source<'src>>() -> impl Parser<'src, I, i64, Extra<'src>> + Clone {
    just("0x")
        .ignore_then(
            any()
                .filter(char::is_ascii_hexdigit)
                .repeated()
                .at_least(1)
                .to_slice(),
        )
        .try_map(|digits, span| i64::from_str_radix(digits, 16).map_err(|e| invalid(&e, span)))
}

fn number_int<'src, I: Source<'src>>() -> impl Parser<'src, I, i64, Extra<'src>> + Clone {
    number_digits().try_map(|digits, span| digits.parse().map_err(|e| invalid(&e, span)))
}

fn number_float_exponent<'src, I: Source<'src>>() -> impl Parser<'src, I, f32, Extra<'src>> + Clone
{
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

fn number_float_basic<'src, I: Source<'src>>() -> impl Parser<'src, I, f32, Extra<'src>> + Clone {
    number_digits()
        .or_not()
        .then(just('.'))
        .then(number_digits())
        .to_slice()
        .try_map(|number: &str, span| number.parse().map_err(|e| invalid(&e, span)))
}

fn number_digits<'src, I: Source<'src>>() -> impl Parser<'src, I, &'src str, Extra<'src>> + Clone {
    any()
        .filter(char::is_ascii_digit)
        .repeated()
        .at_least(1)
        .to_slice()
}

fn invalid<'src>(error: &impl ToString, span: Range<usize>) -> Error<'src> {
    Rich::custom(span, error.to_string())
}

#[cfg(test)]
mod tests {
    use crate::{Number, parse::testing::parse};

    #[test]
    fn number_digits() {
        assert_eq!(parse(super::number_digits(), "123"), Ok("123"));
        assert_eq!(parse(super::number_digits(), "123abc"), Ok("123"));
        assert!(parse(super::number_digits(), "abc").is_err());
    }

    #[test]
    fn number_int() {
        assert_eq!(parse(super::number_int(), "123"), Ok(123));
        assert_eq!(parse(super::number_int(), "123abc"), Ok(123));
        assert_eq!(parse(super::number_int(), "123.456"), Ok(123));
        assert_eq!(parse(super::number_int(), "123.456abc"), Ok(123));
        assert!(parse(super::number_int(), "abc").is_err());
    }

    #[test]
    fn number_hex() {
        assert_eq!(parse(super::number_hex(), "0x123"), Ok(0x123));
        assert_eq!(parse(super::number_hex(), "0x123abc"), Ok(0x0012_3ABC));
        assert_eq!(parse(super::number_hex(), "0x123.456"), Ok(0x123));
        assert!(parse(super::number_hex(), "abc").is_err());
    }

    #[test]
    fn number_float_basic() {
        assert_eq!(parse(super::number_float_basic(), "123.0"), Ok(123.0));
        assert_eq!(parse(super::number_float_basic(), "123.0abc"), Ok(123.0));
        assert_eq!(parse(super::number_float_basic(), "123.456"), Ok(123.456));
        assert_eq!(
            parse(super::number_float_basic(), "123.456abc"),
            Ok(123.456)
        );
        assert_eq!(parse(super::number_float_basic(), "0.01"), Ok(0.01));
        assert_eq!(parse(super::number_float_basic(), "0.5"), Ok(0.5));
        assert!(parse(super::number_float_basic(), "abc").is_err());
    }

    #[test]
    fn number_float_negative() {
        assert_eq!(
            parse(super::number(), "-123.0"),
            Ok(Number::Float32 {
                value: -123.0,
                span: 0..6
            })
        );
        assert_eq!(
            parse(super::number(), "-123.0abc"),
            Ok(Number::Float32 {
                value: -123.0,
                span: 0..6
            })
        );
        assert_eq!(
            parse(super::number(), "-123.456"),
            Ok(Number::Float32 {
                value: -123.456,
                span: 0..8
            })
        );
        assert_eq!(
            parse(super::number(), "-123.456abc"),
            Ok(Number::Float32 {
                value: -123.456,
                span: 0..8
            })
        );
        assert_eq!(
            parse(super::number(), "-0.01"),
            Ok(Number::Float32 {
                value: -0.01,
                span: 0..5
            })
        );
        assert_eq!(
            parse(super::number(), "-0.5"),
            Ok(Number::Float32 {
                value: -0.5,
                span: 0..4
            })
        );
        assert!(parse(super::number(), "-abc").is_err());
    }

    #[test]
    fn number_float_exponent() {
        assert_eq!(
            parse(super::number_float_exponent(), "123.456e-2"),
            Ok(1.23456)
        );
        assert_eq!(
            parse(super::number_float_exponent(), "123.456e+2"),
            Ok(12345.6)
        );
        assert_eq!(
            parse(super::number_float_exponent(), "123.456e2"),
            Ok(12345.6)
        );
        assert_eq!(
            parse(super::number_float_exponent(), "123.456E-2"),
            Ok(1.23456)
        );
        assert_eq!(
            parse(super::number_float_exponent(), "123.456E+2"),
            Ok(12345.6)
        );
        assert_eq!(
            parse(super::number_float_exponent(), "123.456E2"),
            Ok(12345.6)
        );
        assert!(parse(super::number_float_exponent(), "abc").is_err());
    }
}
