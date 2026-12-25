use chumsky::prelude::*;

use crate::Str;

use super::{Extra, Source};

pub fn string<'src, I: Source<'src>>(
    delimiter: char,
) -> impl Parser<'src, I, Str, Extra<'src>> + Clone {
    let content = none_of(delimiter).or(just([delimiter; 2]).to(delimiter));
    let segment = content
        .repeated()
        .collect::<String>()
        .delimited_by(just(delimiter), just(delimiter));
    segment
        .separated_by(just("\\n").padded())
        .at_least(1)
        .collect::<Vec<String>>()
        .map_with(|segments, extra| Str {
            value: segments.join("\n").replace("\\\n", ""),
            span: extra.span(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::testing::parse;

    #[test]
    fn simple() {
        assert_eq!(
            parse(string('"'), "\"hello world\""),
            Ok(Str {
                value: "hello world".to_string(),
                span: 0..13
            })
        );
    }

    #[test]
    fn multiline() {
        assert_eq!(
            parse(string('"'), "\"hello\" \\n \"world\""),
            Ok(Str {
                value: "hello\nworld".to_string(),
                span: 0..18
            })
        );
    }

    #[test]
    fn escaped() {
        assert_eq!(
            parse(string('"'), "\"hello \"\"world\"\"\""),
            Ok(Str {
                value: "hello \"world\"".to_string(),
                span: 0..17
            })
        );
        assert_eq!(
            parse(
                string('"'),
                "\"and he said \"\"hello \"\"\"\"world\"\"\"\"\"\"\""
            ),
            Ok(Str {
                value: "and he said \"hello \"\"world\"\"\"".to_string(),
                span: 0..37
            })
        );
    }

    #[test]
    fn multiline_escape() {
        assert_eq!(
            parse(string('"'), "\"hello\\\nworld\""),
            Ok(Str {
                value: "helloworld".to_string(),
                span: 0..14
            })
        );
        assert_eq!(
            parse(
                string('"'),
                r#""\
                'multi';\
                'line';\
            ""#
            ),
            Ok(Str {
                value: "                'multi';                'line';            ".to_string(),
                span: 0..67
            })
        );
    }
}
