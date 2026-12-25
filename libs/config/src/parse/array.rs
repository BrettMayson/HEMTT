use chumsky::prelude::*;

use crate::{Array, Item, parse::value::eval};

use super::{Extra, Source, value::math};

pub fn array<'src, I: Source<'src>>(
    expand: bool,
) -> impl Parser<'src, I, Array, Extra<'src>> + Clone {
    recursive(|value| {
        value
            .map(Item::Array)
            .or(array_value().recover_with(via_parser(
                none_of("},")
                    .padded()
                    .repeated()
                    .at_least(1)
                    .map_with(|(), extra| Item::Invalid(extra.span())),
            )))
            .padded()
            .separated_by(just(',').padded())
            .allow_trailing()
            .collect::<Vec<_>>()
            .delimited_by(just('{').padded(), just('}').padded())
    })
    .map_with(move |items, extra| Array {
        expand,
        items,
        span: extra.span(),
    })
}

fn array_value<'src, I: Source<'src>>() -> impl Parser<'src, I, Item, Extra<'src>> + Clone {
    choice((
        super::str::string('"').map(Item::Str),
        math().map(Item::Number),
        super::number::number().map(Item::Number),
        eval().map(Item::Expression),
    ))
}

#[cfg(test)]
mod tests {
    use crate::{
        Number,
        parse::testing::{parse, parse_recovery},
    };

    use super::*;

    #[test]
    fn empty() {
        assert_eq!(
            parse(array(false), "{}"),
            Ok(Array {
                expand: false,
                items: vec![],
                span: 0..2,
            })
        );
    }

    #[test]
    fn single() {
        assert_eq!(
            parse(array(false), "{1,2,3}"),
            Ok(Array {
                expand: false,
                items: vec![
                    Item::Number(Number::Int32 {
                        value: 1,
                        span: 1..2,
                    }),
                    Item::Number(Number::Int32 {
                        value: 2,
                        span: 3..4,
                    }),
                    Item::Number(Number::Int32 {
                        value: 3,
                        span: 5..6,
                    }),
                ],
                span: 0..7,
            })
        );
    }

    #[test]
    fn nested() {
        assert_eq!(
            parse(array(false), "{{1,2},{3,4},5}"),
            Ok(Array {
                expand: false,
                items: vec![
                    Item::Array(vec![
                        Item::Number(Number::Int32 {
                            value: 1,
                            span: 2..3
                        }),
                        Item::Number(Number::Int32 {
                            value: 2,
                            span: 4..5
                        }),
                    ]),
                    Item::Array(vec![
                        Item::Number(Number::Int32 {
                            value: 3,
                            span: 8..9
                        }),
                        Item::Number(Number::Int32 {
                            value: 4,
                            span: 10..11
                        }),
                    ]),
                    Item::Number(Number::Int32 {
                        value: 5,
                        span: 13..14
                    }),
                ],
                span: 0..15
            })
        );
    }

    #[test]
    fn trailing() {
        assert_eq!(
            parse_recovery(array(false), "{1,2,3,}").0,
            Some(Array {
                expand: false,
                items: vec![
                    Item::Number(Number::Int32 {
                        value: 1,
                        span: 1..2,
                    }),
                    Item::Number(Number::Int32 {
                        value: 2,
                        span: 3..4,
                    }),
                    Item::Number(Number::Int32 {
                        value: 3,
                        span: 5..6,
                    }),
                ],
                span: 0..8,
            })
        );
    }

    #[test]
    fn invalid_item() {
        assert_eq!(
            parse_recovery(array(false), "{1,2,three,4}").0,
            Some(Array {
                expand: false,
                items: vec![
                    Item::Number(Number::Int32 {
                        value: 1,
                        span: 1..2,
                    }),
                    Item::Number(Number::Int32 {
                        value: 2,
                        span: 3..4,
                    }),
                    Item::Invalid(5..10),
                    Item::Number(Number::Int32 {
                        value: 4,
                        span: 11..12,
                    }),
                ],
                span: 0..13,
            })
        );
    }
}
