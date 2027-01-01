use std::ops::Range;

use chumsky::prelude::*;

use crate::{Class, Ident, Property, Value};

use super::{
    Extra, Source,
    array::array,
    ident::ident,
    value::{invalid, value},
};

fn class_parent<'src, I: Source<'src>>() -> impl Parser<'src, I, Ident, Extra<'src>> + Clone {
    just(':')
        .padded()
        .ignore_then(ident().padded().labelled("class parent"))
}

fn class<'src, I: Source<'src>>(
    property: impl Parser<'src, I, Property, Extra<'src>> + Clone,
) -> impl Parser<'src, I, Class, Extra<'src>> + Clone {
    let properties = just('{')
        .ignore_then(
            property
                .labelled("class property")
                .padded()
                .repeated()
                .collect::<Vec<_>>()
                .padded(),
        )
        .then_ignore(just('}').padded().or_not());
    just("class ")
        .padded()
        .ignore_then(ident().padded().labelled("class name"))
        .then(class_parent().or_not())
        .then(properties.or_not())
        .map(|((name, parent), properties)| match (parent, properties) {
            (None, None) => Class::External { name },
            (parent, properties) => Class::Local {
                name,
                parent,
                err_missing_braces: properties.is_none(),
                properties: properties.unwrap_or_default(),
            },
        })
}

/// What is after the name of an array, `[] = {}` or `[] += {}`
fn array_entry<'src, I: Source<'src>>() -> impl Parser<'src, I, Value, Extra<'src>> + Clone {
    just("[]").padded().ignore_then(
        just('=')
            .padded()
            .ignore_then(
                array(false)
                    .map(Value::Array)
                    .or(value())
                    .padded()
                    .labelled("array value")
                    .recover_with(via_parser(invalid(";"))),
            )
            .or(just("+=")
                .padded()
                .ignore_then(array(true).map(Value::Array))
                .or(value())
                .padded()
                .labelled("array expand value"))
            .recover_with(via_parser(invalid(";"))),
    )
}

/// What is after the name of any other property, `= 1`
fn value_entry<'src, I: Source<'src>>() -> impl Parser<'src, I, Value, Extra<'src>> + Clone {
    just('=').padded().ignore_then(
        value()
            .padded()
            .then_ignore(just(';').rewind())
            .recover_with(via_parser(invalid(";\n}")))
            .padded()
            .labelled("property value"),
    )
}

pub fn property<'src, I: Source<'src>>() -> impl Parser<'src, I, Property, Extra<'src>> + Clone {
    recursive(|property| {
        let entry = ident().labelled("property name").padded().then(choice((
            array_entry().map(|value| (value, true)),
            value_entry().map(|value| (value, false)),
        )));
        choice((
            choice((
                class(property).map(Property::Class),
                just("delete ")
                    .padded()
                    .ignore_then(ident().labelled("delete class name"))
                    .map(Property::Delete),
                entry.map(|(name, (value, expected_array))| Property::Entry {
                    name,
                    value,
                    expected_array,
                }),
            ))
            .then(just(';').padded().or_not())
            .map_with(|(property, semi), extra| {
                if semi.is_some() {
                    property
                } else {
                    Property::MissingSemicolon(property.name().clone(), extra.span())
                }
            }),
            just(';')
                .repeated()
                .at_least(1)
                .padded()
                .map_with(|(), extra| {
                    let span: Range<usize> = extra.span();
                    let span = span.start..span.end - 1;
                    Property::ExtraSemicolon(Ident::new(String::new(), span.clone()), span)
                }),
        ))
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        Str, Value,
        parse::testing::{parse, parse_recovery},
    };

    use super::*;

    #[test]
    fn array() {
        assert_eq!(
            parse(property(), "MyProperty[] = {1,2,3};"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 0..10,
                },
                value: Value::Array(crate::Array {
                    expand: false,
                    items: vec![
                        crate::Item::Number(crate::Number::Int32 {
                            value: 1,
                            span: 16..17,
                        }),
                        crate::Item::Number(crate::Number::Int32 {
                            value: 2,
                            span: 18..19,
                        }),
                        crate::Item::Number(crate::Number::Int32 {
                            value: 3,
                            span: 20..21,
                        }),
                    ],
                    span: 15..22,
                }),
                expected_array: true,
            })
        );
    }

    #[test]
    fn array_expand() {
        assert_eq!(
            parse(property(), "MyProperty[] += {1,2,3};"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 0..10,
                },
                value: Value::Array(crate::Array {
                    expand: true,
                    items: vec![
                        crate::Item::Number(crate::Number::Int32 {
                            value: 1,
                            span: 17..18
                        }),
                        crate::Item::Number(crate::Number::Int32 {
                            value: 2,
                            span: 19..20
                        }),
                        crate::Item::Number(crate::Number::Int32 {
                            value: 3,
                            span: 21..22
                        }),
                    ],
                    span: 16..23,
                }),
                expected_array: true,
            })
        );
    }

    #[test]
    fn array_empty() {
        assert_eq!(
            parse(property(), "MyProperty[] = {};"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 0..10,
                },
                value: Value::Array(crate::Array {
                    expand: false,
                    items: vec![],
                    span: 15..17,
                }),
                expected_array: true,
            })
        );
    }

    #[test]
    fn array_nested() {
        assert_eq!(
            parse(property(), "MyProperty[] = {{1,2,3},{4,5,6}};"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 0..10,
                },
                value: Value::Array(crate::Array {
                    expand: false,
                    items: vec![
                        crate::Item::Array(vec![
                            crate::Item::Number(crate::Number::Int32 {
                                value: 1,
                                span: 17..18
                            }),
                            crate::Item::Number(crate::Number::Int32 {
                                value: 2,
                                span: 19..20
                            }),
                            crate::Item::Number(crate::Number::Int32 {
                                value: 3,
                                span: 21..22
                            }),
                        ]),
                        crate::Item::Array(vec![
                            crate::Item::Number(crate::Number::Int32 {
                                value: 4,
                                span: 25..26,
                            }),
                            crate::Item::Number(crate::Number::Int32 {
                                value: 5,
                                span: 27..28,
                            }),
                            crate::Item::Number(crate::Number::Int32 {
                                value: 6,
                                span: 29..30,
                            }),
                        ]),
                    ],
                    span: 15..32,
                }),
                expected_array: true,
            })
        );
    }

    #[test]
    fn array_nested_missing() {
        assert_eq!(
            parse_recovery(property(), "MyProperty[] = {{1,2,3},{4,5,6};").0,
            Some(Property::Entry {
                expected_array: true,
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 0..10,
                },
                value: Value::Invalid(15..31),
            })
        );
    }

    #[test]
    fn string() {
        assert_eq!(
            parse(property(), "MyProperty = \"Hello, World!\";"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 0..10,
                },
                value: Value::Str(Str {
                    value: "Hello, World!".to_string(),
                    span: 13..28,
                }),
                expected_array: false,
            })
        );
    }

    #[test]
    fn number() {
        assert_eq!(
            parse(property(), "MyProperty = 1234;"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 0..10,
                },
                value: Value::Number(crate::Number::Int32 {
                    value: 1234,
                    span: 13..17,
                }),
                expected_array: false,
            })
        );
        assert_eq!(
            parse(property(), "MyProperty = 1.2;"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 0..10,
                },
                value: Value::Number(crate::Number::Float32 {
                    value: 1.2,
                    span: 13..16,
                }),
                expected_array: false,
            })
        );
        assert!(parse(property(), "MyProperty = 1.;").is_err());
        assert!(parse(property(), "MyProperty = 1.0.2;").is_err());
        assert!(parse(property(), "MyProperty = 1.2;").is_ok());
        assert!(parse(property(), "MyProperty = 1 ;").is_ok());
    }

    #[test]
    fn class_external() {
        use super::*;

        assert_eq!(
            parse_recovery(property(), "class MyClass;"),
            (
                Some(Property::Class(Class::External {
                    name: crate::Ident {
                        value: "MyClass".to_string(),
                        span: 6..13,
                    }
                })),
                vec![]
            )
        );
    }

    #[test]
    fn class_local() {
        use super::*;

        assert_eq!(
            parse_recovery(property(), "class MyClass { MyProperty = 1; };"),
            (
                Some(Property::Class(Class::Local {
                    name: crate::Ident {
                        value: "MyClass".to_string(),
                        span: 6..13,
                    },
                    parent: None,
                    properties: vec![crate::Property::Entry {
                        name: crate::Ident {
                            value: "MyProperty".to_string(),
                            span: 16..26,
                        },
                        value: crate::Value::Number(crate::Number::Int32 {
                            value: 1,
                            span: 29..30,
                        }),
                        expected_array: false,
                    }],
                    err_missing_braces: false,
                })),
                vec![]
            )
        );
    }

    #[test]
    fn no_whitespace() {
        assert_eq!(
            parse(property(), "MyProperty=1234;"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 0..10,
                },
                value: Value::Number(crate::Number::Int32 {
                    value: 1234,
                    span: 11..15,
                }),
                expected_array: false,
            })
        );
    }

    #[test]
    fn plenty_whitespace() {
        assert_eq!(
            parse(property(), "   MyProperty     =      1234;"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "MyProperty".to_string(),
                    span: 3..13,
                },
                value: Value::Number(crate::Number::Int32 {
                    value: 1234,
                    span: 25..29,
                }),
                expected_array: false,
            })
        );
    }

    #[test]
    fn math() {
        assert_eq!(
            parse(property(), "math = 1 + 1;"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "math".to_string(),
                    span: 0..4,
                },
                value: Value::Number(crate::Number::Int32 {
                    value: 2,
                    span: 7..12,
                }),
                expected_array: false,
            })
        );
        assert_eq!(
            parse(property(), "math = -0.01*0.5;"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "math".to_string(),
                    span: 0..4,
                },
                value: Value::Number(crate::Number::Float32 {
                    value: -0.01 * 0.5,
                    span: 7..16,
                }),
                expected_array: false,
            })
        );
        assert!(parse(property(), "math = 1 + one;").is_err());
    }

    #[test]
    fn invalid_external_with_parent() {
        assert_eq!(
            parse_recovery(property(), "class MyClass: MyParent;"),
            (
                Some(Property::Class(Class::Local {
                    name: crate::Ident {
                        value: "MyClass".to_string(),
                        span: 6..13,
                    },
                    parent: Some(crate::Ident {
                        value: "MyParent".to_string(),
                        span: 15..23,
                    }),
                    properties: vec![],
                    err_missing_braces: true,
                })),
                vec![]
            )
        );
    }

    #[test]
    fn invalid_unquoted_text() {
        // Unquoted text should fail (not a valid value type)
        assert!(parse(property(), "MyProperty = hello;").is_err());
        assert!(parse(property(), "MyProperty = world;").is_err());
        assert!(parse(property(), "MyProperty = some_identifier;").is_err());
    }

    #[test]
    fn invalid_math_expressions() {
        // Incomplete math - trailing operator
        let (result, _) = parse_recovery(property(), "math = 1 + 2 +;");
        assert!(result.is_some());
        // Should recover with Invalid value
        if let Some(Property::Entry { value, .. }) = result {
            assert!(matches!(value, Value::Invalid(_)));
        }

        // Leading operator
        assert!(parse(property(), "math = + 1;").is_err());

        // Double operators
        assert!(parse(property(), "math = 1 ++ 2;").is_err());

        // Invalid function names
        assert!(parse(property(), "math = foo(10);").is_err());
        assert!(parse(property(), "math = bar(5 + 3);").is_err());

        // Non-numeric function arguments
        assert!(parse(property(), "math = sin(abc);").is_err());
    }

    #[test]
    fn invalid_malformed_numbers() {
        // Multiple dots
        assert!(parse(property(), "MyProperty = 1.2.3;").is_err());

        // Text after number without operator
        assert!(parse(property(), "MyProperty = 123 abc;").is_err());
    }

    #[test]
    fn invalid_array_mismatched_braces() {
        // Missing closing brace
        let (result, _) = parse_recovery(property(), "MyProperty[] = {1, 2, 3;");
        assert!(result.is_some());
        // Should recover with Invalid value
        if let Some(Property::Entry { value, .. }) = result {
            assert!(matches!(value, Value::Invalid(_)));
        }

        // Missing opening brace - tries to parse "1" as value
        let result = parse(property(), "MyProperty[] = 1;");
        // This succeeds but returns just the number value (not as array)
        assert!(result.is_ok());
    }

    #[test]
    fn invalid_empty_property_name() {
        // Empty property name
        assert!(parse(property(), "= 123;").is_err());
    }

    #[test]
    fn invalid_missing_equals() {
        // Missing equals sign
        assert!(parse(property(), "MyProperty 123;").is_err());
    }

    #[test]
    fn valid_math_with_functions() {
        // Valid math functions should work
        assert_eq!(
            parse(property(), "math = rad(180);"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "math".to_string(),
                    span: 0..4,
                },
                value: Value::Number(crate::Number::Float32 {
                    value: std::f64::consts::PI as f32,
                    span: 7..15,
                }),
                expected_array: false,
            })
        );

        // sin(0) returns 0 as Int32 (whole number)
        assert_eq!(
            parse(property(), "math = sin(0);"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "math".to_string(),
                    span: 0..4,
                },
                value: Value::Number(crate::Number::Int32 {
                    value: 0,
                    span: 7..13,
                }),
                expected_array: false,
            })
        );

        // cos(0) returns 1 as Int32 (whole number)
        assert_eq!(
            parse(property(), "math = cos(0);"),
            Ok(Property::Entry {
                name: crate::Ident {
                    value: "math".to_string(),
                    span: 0..4,
                },
                value: Value::Number(crate::Number::Int32 {
                    value: 1,
                    span: 7..13,
                }),
                expected_array: false,
            })
        );
    }
}
