//! # Parse

use std::ops::Range;

use chumsky::{
    input::{SliceInput, StrInput},
    prelude::*,
};
use hemtt_workspace::reporting::{CharIndex, Processed};

use crate::Config;

use self::property::property;

mod array;
mod ident;
mod number;
mod property;
mod str;
mod value;

/// An error of the parser, the span is in characters
pub type Error<'src> = Rich<'src, char, Range<usize>>;
type Extra<'src> = extra::Err<Error<'src>>;

/// Text with spans in characters, like those of [`Processed`]
///
/// With these spans, [`Processed`] knows everything else about the code: the file it is from, the
/// macros it is from, and the conditional directives around it.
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

fn source<'src>(text: &'src str, index: &'src CharIndex) -> impl Source<'src> {
    text.map_span(|span: SimpleSpan| index.to_chars(span.into_range()))
}

/// Parse a preprocessed config file.
///
/// There can be a config as well as errors, the parts that could not be parsed are then invalid
/// values.
#[must_use]
pub fn parse(processed: &Processed) -> (Option<Config>, Vec<Error<'_>>) {
    config()
        .parse(source(processed.as_str(), processed.char_index()))
        .into_output_errors()
}

fn config<'src, I: Source<'src>>() -> impl Parser<'src, I, Config, Extra<'src>> {
    choice((
        property()
            .padded()
            .repeated()
            .collect()
            .then_ignore(end())
            .map(Config),
        end().padded().map(|()| Config(vec![])),
    ))
}

#[cfg(test)]
/// Parse the start of a text, the rest of it is ignored
mod testing {
    use std::ops::Range;

    use chumsky::{input::MappedSpan, prelude::*};

    use super::{Error, Extra};

    type TestSource<'src> = MappedSpan<Range<usize>, &'src str, fn(SimpleSpan) -> Range<usize>>;

    /// What the parser recovered, and the errors
    pub fn parse_recovery<'src, O>(
        parser: impl Parser<'src, TestSource<'src>, O, Extra<'src>>,
        text: &'src str,
    ) -> (Option<O>, Vec<Error<'src>>) {
        assert!(text.is_ascii(), "the spans are in bytes");
        parser
            .lazy()
            .parse(text.map_span(SimpleSpan::into_range as fn(_) -> _))
            .into_output_errors()
    }

    /// Fails if there are any errors, also if the parser recovered from them
    pub fn parse<'src, O>(
        parser: impl Parser<'src, TestSource<'src>, O, Extra<'src>>,
        text: &'src str,
    ) -> Result<O, Vec<Error<'src>>> {
        let (output, errors) = parse_recovery(parser, text);
        output.filter(|_| errors.is_empty()).ok_or(errors)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        Config,
        parse::{config, testing::parse},
    };

    #[test]
    fn empty() {
        assert_eq!(parse(config(), r"",), Ok(Config(vec![]),));
        assert_eq!(parse(config(), r"   ",), Ok(Config(vec![]),));
    }

    #[test]
    fn single_item() {
        assert_eq!(
            parse(config(), r#"MyData = "Hello World";"#,),
            Ok(Config(vec![crate::Property::Entry {
                name: crate::Ident {
                    value: "MyData".to_string(),
                    span: 0..6,
                },
                value: crate::Value::Str(crate::Str {
                    value: "Hello World".to_string(),
                    span: 9..22,
                }),
                expected_array: false,
            },]),)
        );
    }

    #[test]
    fn multiple_items() {
        assert_eq!(
            parse(config(), r#"MyData = "Hello World"; MyOtherData = 1234;"#,),
            Ok(Config(vec![
                crate::Property::Entry {
                    name: crate::Ident {
                        value: "MyData".to_string(),
                        span: 0..6,
                    },
                    value: crate::Value::Str(crate::Str {
                        value: "Hello World".to_string(),
                        span: 9..22,
                    }),
                    expected_array: false,
                },
                crate::Property::Entry {
                    name: crate::Ident {
                        value: "MyOtherData".to_string(),
                        span: 24..35,
                    },
                    value: crate::Value::Number(crate::Number::Int32 {
                        value: 1234,
                        span: 38..42,
                    }),
                    expected_array: false,
                },
            ]),)
        );
    }

    #[test]
    fn class() {
        assert_eq!(
            parse(
                config(),
                r#"class MyClass {
                    MyData = "Hello World";
                    MyOtherData = 1234;
                };"#,
            ),
            Ok(Config(vec![crate::Property::Class(crate::Class::Local {
                name: crate::Ident {
                    value: "MyClass".to_string(),
                    span: 6..13,
                },
                parent: None,
                properties: vec![
                    crate::Property::Entry {
                        name: crate::Ident {
                            value: "MyData".to_string(),
                            span: 36..42,
                        },
                        value: crate::Value::Str(crate::Str {
                            value: "Hello World".to_string(),
                            span: 45..58,
                        }),
                        expected_array: false,
                    },
                    crate::Property::Entry {
                        name: crate::Ident {
                            value: "MyOtherData".to_string(),
                            span: 80..91,
                        },
                        value: crate::Value::Number(crate::Number::Int32 {
                            value: 1234,
                            span: 94..98,
                        }),
                        expected_array: false,
                    },
                ],
                err_missing_braces: false,
            }),]),)
        );
    }

    #[test]
    fn nested_class() {
        assert_eq!(
            parse(
                config(),
                r#"class Outer {
                    class Inner {
                        MyData = "Hello World";
                        MyOtherData = 1234;
                    };
                };"#,
            ),
            Ok(Config(vec![crate::Property::Class(crate::Class::Local {
                err_missing_braces: false,
                name: crate::Ident {
                    value: "Outer".to_string(),
                    span: 6..11,
                },
                parent: None,
                properties: vec![crate::Property::Class(crate::Class::Local {
                    name: crate::Ident {
                        value: "Inner".to_string(),
                        span: 40..45,
                    },
                    parent: None,
                    properties: vec![
                        crate::Property::Entry {
                            name: crate::Ident {
                                value: "MyData".to_string(),
                                span: 72..78,
                            },
                            value: crate::Value::Str(crate::Str {
                                value: "Hello World".to_string(),
                                span: 81..94
                            }),
                            expected_array: false,
                        },
                        crate::Property::Entry {
                            name: crate::Ident {
                                value: "MyOtherData".to_string(),
                                span: 120..131
                            },
                            value: crate::Value::Number(crate::Number::Int32 {
                                value: 1234,
                                span: 134..138
                            }),
                            expected_array: false,
                        },
                    ],
                    err_missing_braces: false,
                })],
            }),]),)
        );
    }

    #[test]
    fn spans_are_in_characters() {
        let text = "a = \"日本語 🍌\"; b = 1; c = ð;";
        let index = super::CharIndex::new(text);
        let (config, errors) =
            chumsky::Parser::parse(&config(), super::source(text, &index)).into_output_errors();
        let extract = |span: std::ops::Range<usize>| &text[index.to_bytes(span)];
        let config = config.expect("recovers");
        let [
            crate::Property::Entry { value: a, .. },
            crate::Property::Entry { value: b, .. },
            crate::Property::Entry { value: c, .. },
        ] = config.0.as_slice()
        else {
            panic!("{config:?}");
        };
        assert_eq!(extract(a.span().clone()), "\"日本語 🍌\"");
        assert_eq!(extract(b.span().clone()), "1");
        assert_eq!(extract(c.span().clone()), "ð");
        assert_eq!(errors.len(), 1);
        assert_eq!(extract(errors[0].span().clone()), "ð");
    }
}
