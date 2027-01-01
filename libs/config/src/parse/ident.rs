use chumsky::prelude::*;

use crate::Ident;

use super::{Extra, Source};

pub fn ident<'src, I: Source<'src>>() -> impl Parser<'src, I, Ident, Extra<'src>> + Clone {
    any()
        .filter(|c: &char| c.is_ascii_alphanumeric() || *c == '_')
        .repeated()
        .at_least(1)
        .to_slice()
        .map_with(|value: &str, extra| Ident {
            value: value.to_string(),
            span: extra.span(),
        })
}

#[cfg(test)]
mod tests {
    use crate::{Ident, parse::testing::parse};

    #[test]
    fn ident() {
        assert_eq!(
            parse(super::ident(), "abc"),
            Ok(Ident {
                value: "abc".to_string(),
                span: 0..3,
            })
        );
        assert_eq!(
            parse(super::ident(), "abc123"),
            Ok(Ident {
                value: "abc123".to_string(),
                span: 0..6,
            })
        );
        assert_eq!(
            parse(super::ident(), "abc_123"),
            Ok(Ident {
                value: "abc_123".to_string(),
                span: 0..7,
            })
        );
    }
}
