//! Documentation and completion of the properties in `CfgVehicles`,
//! `CfgWeapons`, `CfgMagazines` and `CfgAmmo`.

use std::fmt::Write;

use arma3_wiki::model::{ConfigProperty, ConfigReference, ConfigType};
use hemtt_sqf::parser::database::Database;
use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, CompletionTextEdit, Documentation, InsertTextFormat,
    MarkupContent, MarkupKind, TextEdit,
};

use crate::{
    lexer::{Kind, Token},
    sqf::hover::{WIKI, markdown},
    text,
};

/// The classes around the end of `tokens`, outermost first. `None` when it
/// isn't directly in a class, but in the value of an array for example.
fn classes<'a>(source: &'a str, tokens: &[Token]) -> Option<Vec<&'a str>> {
    let mut open: Vec<Option<&str>> = Vec::new();
    // the name in the `class name` or `class name: parent` being read
    let mut name = None;
    let mut after_class = false;
    for token in tokens {
        match token.kind {
            Kind::Word if after_class => {
                name = Some(token.text(source));
                after_class = false;
            }
            Kind::Word if token.text(source) == "class" => after_class = true,
            // the parent, or a macro in the name
            Kind::Word
            | Kind::Directive
            | Kind::LineComment
            | Kind::BlockComment
            | Kind::Punct(':' | '(' | ')' | ',') => {}
            Kind::Punct('{') => open.push(name.take()),
            Kind::Punct('}') => {
                open.pop();
                name = None;
            }
            _ => {
                name = None;
                after_class = false;
            }
        }
    }
    open.into_iter().collect()
}

/// The documented properties of the classes that the end of `tokens` is in.
fn reference<'a>(
    database: &'a Database,
    source: &str,
    tokens: &[Token],
) -> Option<(&'a ConfigReference, bool)> {
    let classes = classes(source, tokens)?;
    // `class CfgVehicles { class vehicle {`
    let (root, [_, nested @ ..]) = classes.split_first()? else {
        return None;
    };
    Some((database.wiki().config().get(root)?, !nested.is_empty()))
}

/// Documentation of the property at `index`, where it is given a value.
pub fn hover(database: &Database, source: &str, tokens: &[Token], index: usize) -> Option<String> {
    let token = tokens.get(index).filter(|t| t.kind == Kind::Word)?;
    let is_assigned = tokens
        .get(index + 1)
        .is_some_and(|t| t.is_punct('=') || t.is_punct('['));
    if !is_assigned || !at_statement(&tokens[..index]) {
        return None;
    }
    let (reference, nested) = reference(database, source, &tokens[..index])?;
    let name = token.text(source);
    let properties: Vec<_> = reference.lookup(name).collect();
    (!properties.is_empty()).then(|| {
        let mut markdown = properties
            .into_iter()
            .map(|property| property_markdown(reference, name, property))
            .collect::<Vec<_>>()
            .join("\n\n---\n\n");
        if nested {
            markdown.push_str("\n\n*The wiki does not say which classes this is for, it could mean something else here.*");
        }
        markdown
    })
}

/// The properties that start with the word being typed at the end of `tokens`.
pub fn completions(database: &Database, source: &str, tokens: &[Token]) -> Vec<CompletionItem> {
    let Some((word, before)) = tokens.split_last() else {
        return Vec::new();
    };
    if word.kind != Kind::Word || !at_statement(before) {
        return Vec::new();
    }
    let Some((reference, _)) = reference(database, source, before) else {
        return Vec::new();
    };
    let range = text::range_at(source, &word.span);
    reference
        .complete(word.text(source))
        .into_iter()
        .filter_map(|name| {
            let property = reference.lookup(name).next()?;
            let new_text = match &property.typ {
                // a class isn't a property
                ConfigType::Class => return None,
                ConfigType::Array(inner) if **inner == ConfigType::String => {
                    format!("{name}[] = {{\"$1\"}};")
                }
                ConfigType::Array(_) => format!("{name}[] = {{$1}};"),
                ConfigType::String => format!("{name} = \"$1\";"),
                _ => format!("{name} = $1;"),
            };
            Some(CompletionItem {
                label: name.to_string(),
                kind: Some(CompletionItemKind::PROPERTY),
                detail: Some(format!("{} {}", reference.name, property.typ)),
                documentation: Some(Documentation::MarkupContent(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: property_markdown(reference, name, property),
                })),
                insert_text_format: Some(InsertTextFormat::SNIPPET),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit { range, new_text })),
                ..Default::default()
            })
        })
        .collect()
}

/// If what follows `tokens` is the start of a property or class.
fn at_statement(tokens: &[Token]) -> bool {
    tokens
        .iter()
        .rev()
        .find(|t| !t.is_trivia())
        .is_some_and(|t| matches!(t.kind, Kind::Punct('{' | '}' | ';' | ')') | Kind::Directive))
}

fn property_markdown(reference: &ConfigReference, name: &str, property: &ConfigProperty) -> String {
    let mut string = format!(
        "## {name}\n[BI Wiki]({WIKI}{})\n\n{}",
        reference.page.replace(' ', "_"),
        property.typ,
    );
    if property.inferred {
        string.push_str(" (from the example)");
    }
    if let Some(default) = &property.default {
        write!(string, ", default `{default}`").expect("writing to a string");
    }
    if let Some(class) = &property.class {
        write!(string, ", in `{class}`").expect("writing to a string");
    }
    if let Some(game) = &property.game {
        write!(string, ", {game} only").expect("writing to a string");
    }
    if let Some(desc) = &property.desc {
        write!(string, "\n\n{}", markdown(&reference.page, desc)).expect("writing to a string");
    }
    string
}

#[cfg(test)]
mod tests {
    use hemtt_sqf::parser::database::Database;
    use tower_lsp::lsp_types::CompletionTextEdit;

    use super::{completions, hover};
    use crate::lexer::{Kind, Language, lex};

    fn hover_at(source: &str, word: &str) -> Option<String> {
        let tokens = lex(source, Language::Config);
        let index = tokens
            .iter()
            .position(|t| t.kind == Kind::Word && t.text(source) == word)
            .expect("in the source");
        hover(&Database::a3(false), source, &tokens, index)
    }

    #[test]
    fn hovers_a_property() {
        let source = "class CfgWeapons {\n    class Rifle;\n    class my_rifle: Rifle {\n        // comment\n        aiRateOfFire = 1;\n        muzzles[] = {this};\n    };\n    access = 1;\n};";
        let markdown = hover_at(source, "aiRateOfFire").expect("documented");
        assert!(
            markdown.contains("Float, default `5.0`, in `ModeClass`"),
            "{markdown}"
        );
        assert!(!markdown.contains("something else here"));
        // not in a weapon
        assert_eq!(hover_at(source, "access"), None);
        assert_eq!(hover_at(source, "my_rifle"), None);
        assert_eq!(hover_at(source, "this"), None);
        let nested = source.replace("aiRateOfFire = 1;", "class Single { aiRateOfFire = 1; };");
        assert!(
            hover_at(&nested, "aiRateOfFire").is_some_and(|m| m.contains("something else here"))
        );
        assert_eq!(
            hover_at(
                "class CfgOther { class a { aiRateOfFire = 1; }; };",
                "aiRateOfFire"
            ),
            None
        );
    }

    #[test]
    fn completes_properties() {
        let database = Database::a3(false);
        let complete = |source: &str| {
            completions(&database, source, &lex(source, Language::Config))
                .into_iter()
                .map(|item| match item.text_edit {
                    Some(CompletionTextEdit::Edit(edit)) => edit.new_text,
                    _ => panic!("has an edit"),
                })
                .collect::<Vec<_>>()
        };
        let open = "class CfgWeapons { class GVAR(rifle): Rifle { scope = 2; ";
        assert_eq!(
            complete(&format!("{open}aiRateOfFireDist")),
            ["aiRateOfFireDistance = $1;"]
        );
        assert_eq!(
            complete(&format!("{open}ALLOWEDs")),
            ["allowedslots[] = {$1};"]
        );
        let none: [&str; 0] = [];
        // a value, an array and a parent
        assert_eq!(complete(&format!("{open}x = aiRateOfFireDist")), none);
        assert_eq!(complete(&format!("{open}x[] = {{aiRateOfFireDist")), none);
        assert_eq!(
            complete("class CfgWeapons { class x: aiRateOfFireDist"),
            none
        );
    }
}
