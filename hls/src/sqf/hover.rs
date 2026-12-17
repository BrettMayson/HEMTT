use std::fmt::Write;

use arma3_wiki::model::{
    Arg, ArraySizedElement, Call, Command, Function, Locality, Param, Since, Syntax, Value,
};
use hemtt_sqf::parser::database::Database;
use regex::Regex;
use tower_lsp::lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position};
use url::Url;

use crate::{
    files::FileCache,
    functions,
    lexer::{self, Kind, Language},
    text,
    workspace::EditorWorkspaces,
};

use super::{SqfAnalyzer, events};

pub const WIKI: &str = "https://community.bistudio.com/wiki/";

impl SqfAnalyzer {
    /// Documentation for the command or function under the cursor.
    pub async fn hover(&self, url: &Url, position: Position) -> Option<Hover> {
        if Language::from_url(url)? != Language::Sqf {
            return None;
        }
        let text = FileCache::get().text(url)?;
        let offset = text::offset_at(&text, position);
        let tokens = lexer::lex(&text, Language::Sqf);
        let at = |kind: Kind| {
            tokens
                .iter()
                .position(|t| t.span.start <= offset && offset <= t.span.end && t.kind == kind)
        };
        let Some(token) = at(Kind::Word).map(|index| &tokens[index]) else {
            let index = at(Kind::String)?;
            let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
            let database = self.get_database(&workspace).ok()?;
            return Some(markdown_hover(
                events::hover(&database, &text, &tokens, index)?,
                Some(text::range_at(&text, &tokens[index].span)),
            ));
        };
        let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
        if let Ok(source) = workspace.join_url(url)
            && let Some((path, range)) = functions::at(&workspace, &source, &text, offset)
        {
            let mut value = format!("**{}**", path.filename().trim_end_matches(".sqf"));
            if let Some(header) = functions::header(&workspace, &path) {
                write!(value, "\n\n```text\n{header}\n```").expect("writing to a string");
            }
            return Some(markdown_hover(value, Some(text::range_at(&text, &range))));
        }
        let database = self.get_database(&workspace).ok()?;
        let word = token.text(&text);
        let value = if let Some(command) = database.wiki().commands().get(word) {
            command_markdown(command, &database)
        } else {
            let (package, function) = database.wiki().functions().find(word)?;
            function_markdown(package, function)
        };
        Some(markdown_hover(
            value,
            Some(text::range_at(&text, &token.span)),
        ))
    }
}

const fn markdown_hover(value: String, range: Option<tower_lsp::lsp_types::Range>) -> Hover {
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        range,
    }
}

/// A command's wiki page, as markdown.
pub fn command_markdown(command: &Command, database: &Database) -> String {
    let mut sections = vec![
        format!(
            "## {}\n{}\n\n{}{}{}",
            command.name(),
            if database.wiki().is_custom_command(command.name()) {
                "Custom Command".to_string()
            } else {
                format!("[BI Wiki]({WIKI}{})", command.name().replace(' ', "_"))
            },
            markdown_since(command.since()),
            markdown_locality(*command.argument_loc(), "Argument"),
            markdown_locality(*command.effect_loc(), "Effect"),
        ),
        markdown(command.name(), command.description()),
    ];
    for syntax in command.syntax() {
        sections.push(format!(
            "### Syntax\n{}",
            markdown_syntax(
                command.name(),
                &command_usage(command.name(), syntax.call()),
                syntax
            )
        ));
    }
    for example in command.examples() {
        sections.push(format!(
            "### Example\n{}",
            markdown(command.name(), example),
        ));
    }
    sections.join("\n\n---\n\n")
}

/// The page to read about a function: the source file for a mod's, or the wiki.
fn function_source(function: &Function) -> Option<String> {
    function.source().map(ToString::to_string).or_else(|| {
        let name = function.name();
        ["bis_", "bin_"]
            .iter()
            .any(|prefix| name.to_lowercase().starts_with(prefix))
            .then(|| format!("{WIKI}{name}"))
    })
}

/// A function's documentation, as markdown.
pub fn function_markdown(package: &str, function: &Function) -> String {
    let name = function.name();
    let mut title = format!("## {name}\n");
    if let Some(source) = function_source(function) {
        let label = if source.starts_with(WIKI) {
            "BI Wiki"
        } else {
            "Source"
        };
        write!(title, "[{label}]({source}) ").expect("writing to a string");
    }
    writeln!(title, "`{package}`\n").expect("writing to a string");
    if !function.public() {
        title.push_str("**Internal**, not meant to be used by other mods\n\n");
    }
    if function.scheduled() {
        title.push_str("Must be run in the scheduled environment\n\n");
    }
    if let Some(since) = function.since() {
        title.push_str(&markdown_since(since));
    }
    title.push_str(&markdown_locality(function.argument_loc(), "Argument"));
    title.push_str(&markdown_locality(function.effect_loc(), "Effect"));
    let mut sections = vec![title];
    if !function.description().is_empty() {
        sections.push(markdown(name, function.description()));
    }
    for syntax in function.syntax() {
        sections.push(format!(
            "### Syntax\n{}",
            markdown_syntax(name, &function_usage(function, syntax.call()), syntax)
        ));
    }
    for example in function.examples() {
        // only the wiki marks code, the headers of mods are just the code
        let example = if example.contains("<sqf") {
            markdown(name, example)
        } else {
            format!("```sqf\n{example}\n```")
        };
        sections.push(format!("### Example\n{example}"));
    }
    sections.join("\n\n---\n\n")
}

pub fn markdown(name: &str, s: &str) -> String {
    let s = markdown_code(s);
    let s = markdown_feature(&s);
    markdown_links(name, &s)
}

fn markdown_links(name: &str, source: &str) -> String {
    let mut string = source.to_string();
    // [[link|text]] or [[link]]
    let regex = Regex::new(r"(?m)\[\[(.+?)\]\]").expect("Failed to compile regex");
    let result = regex.captures_iter(source);
    for mat in result {
        let link = mat.get(1).expect("Failed to get capture group 1").as_str();
        if link.contains('|') {
            let mut parts = link.split('|');
            let link = parts.next().expect("Failed to get link part");
            let text = parts.next().expect("Failed to get text part");
            string = string.replace(
                mat.get(0).expect("Failed to get full match").as_str(),
                &format!("[{}]({WIKI}{})", text, link.replace(' ', "_")),
            );
            continue;
        }
        string = string.replace(
            &format!("[[{link}]]"),
            &format!("[{link}]({WIKI}{})", link.replace(' ', "_")),
        );
    }

    // {{Link|Example 5}}
    let regex = Regex::new(r"(?m)\{\{Link\|(.+?)\}\}").expect("Failed to compile regex");
    let source = string.clone();
    let result = regex.captures_iter(&source);
    for mat in result {
        let link = mat.get(1).expect("Failed to get capture group 1").as_str();
        string = string.replace(
            mat.get(0).expect("Failed to get full match").as_str(),
            &if link.starts_with('#') {
                format!(
                    "[{}](https://community.bistudio.com/wiki/{}{})",
                    link.trim_start_matches('#'),
                    name.replace(' ', "_"),
                    link.replace(' ', "_"),
                )
            } else {
                format!("[{link}]({WIKI}{})", link.replace(' ', "_"))
            },
        );
    }
    string
}

fn markdown_feature(source: &str) -> String {
    let mut string = source.to_string();
    let regex = Regex::new(r"(?mis)\{\{\s?Feature\s?\|\s?(.+?)\s?\|\s?(.+)\}\}")
        .expect("Failed to compile regex");
    let result = regex.captures_iter(source);
    for mat in result {
        let feature = mat.get(1).expect("Failed to get capture group 1").as_str();
        let text = mat.get(2).expect("Failed to get capture group 2").as_str();
        string = string.replace(
            mat.get(0).expect("Failed to get full match").as_str(),
            &format!(
                "### {}\n{}",
                {
                    let mut chars = feature.chars();
                    chars
                        .next()
                        .map_or_else(String::new, |f| f.to_uppercase().chain(chars).collect())
                },
                text
            ),
        );
    }
    string
}

fn markdown_code(source: &str) -> String {
    // <sqf inline>...</sqf>
    let regex = Regex::new(r"(?ms)<sqf inline>(.+?)</sqf>").expect("Failed to compile regex");
    let result = regex.captures_iter(source);
    let mut string = source.to_string();
    for mat in result {
        let text = mat.get(1).expect("Failed to get capture group 1").as_str();
        string = string.replace(
            mat.get(0).expect("Failed to get full match").as_str(),
            &format!("`{text}`"),
        );
    }

    // <sqf>...</sqf>
    let regex = Regex::new(r"(?ms)<sqf>(.+?)</sqf>").expect("Failed to compile regex");
    let result = regex.captures_iter(&string);
    let mut string = string.clone();
    for mat in result {
        let text = mat.get(1).expect("Failed to get capture group 1").as_str();
        string = string.replace(
            mat.get(0).expect("Failed to get full match").as_str(),
            &format!("```sqf\n{text}\n```"),
        );
    }

    // {{hl|text}}
    let regex = Regex::new(r"(?m)\{\{hl\|(.+?)\}\}").expect("Failed to compile regex");
    let result = regex.captures_iter(&string);
    let mut string = string.clone();
    for mat in result {
        let text = mat.get(1).expect("Failed to get capture group 1").as_str();
        string = string.replace(
            mat.get(0).expect("Failed to get full match").as_str(),
            &format!("`{text}`"),
        );
    }
    string
}

pub fn markdown_locality(locality: Locality, context: &str) -> String {
    format!(
        "[{} {}](https://community.bistudio.com/wiki/Multiplayer_Scripting#Locality)\n\n",
        context,
        match locality {
            Locality::Server => "Server".to_string(),
            Locality::Global => "Global".to_string(),
            Locality::Unspecified => return String::new(),
            Locality::Local => "Local".to_string(),
        }
    )
}

pub fn markdown_since(since: &Since) -> String {
    since.arma_3().map_or_else(String::new, |arma3| format!(
            "Since [Arma 3 {arma3}](https://community.bistudio.com/wiki/Category:Introduced_with_Arma_3_version_{arma3})\n\n"
        ))
}

/// How a command is written, such as `unit setDamage [damage, useEffects]`
fn command_usage(name: &str, call: &Call) -> String {
    match call {
        Call::Nular => name.to_string(),
        Call::Unary(rhs) => format!("{name} {}", argument_label(rhs)),
        Call::Binary(lhs, rhs) => {
            format!("{} {name} {}", argument_label(lhs), argument_label(rhs))
        }
    }
}

/// How a function is called, such as `[unit, damage] call ace_fnc_example`
pub fn function_usage(function: &Function, call: &Call) -> String {
    let name = function.name();
    let keyword = if function.scheduled() {
        "spawn"
    } else {
        "call"
    };
    match call {
        // `spawn` has no form without arguments
        Call::Nular if function.scheduled() => format!("[] {keyword} {name}"),
        Call::Nular => format!("{keyword} {name}"),
        Call::Unary(arguments) | Call::Binary(_, arguments) => {
            format!("{} {keyword} {name}", argument_label(arguments))
        }
    }
}

/// An argument as it is written, with the names of its parts.
pub fn argument_label(arg: &Arg) -> String {
    match arg {
        Arg::Item(name) => name.clone(),
        Arg::Array(args) => format!("[{}]", argument_labels(args)),
        Arg::InfiniteItem(arg) => format!("{}, ...", argument_label(arg)),
        Arg::InfiniteFlat(args) => format!("{}, ...", argument_labels(args)),
    }
}

fn argument_labels(args: &[Arg]) -> String {
    args.iter()
        .map(argument_label)
        .collect::<Vec<_>>()
        .join(", ")
}

fn markdown_syntax(name: &str, usage: &str, syntax: &Syntax) -> String {
    let mut string = format!("```sqf\n{usage}\n```\n");
    for param in [syntax.left(), syntax.right()].into_iter().flatten() {
        markdown_param(&mut string, name, param);
    }
    write!(string, "\nReturns: {}", markdown_type(syntax.ret().typ()))
        .expect("Failed to write to string");
    if let Some(desc) = syntax.ret().description().filter(|d| !d.is_empty()) {
        write!(string, " - {}", markdown(name, desc)).expect("Failed to write to string");
    }
    string.push('\n');
    string
}

pub fn markdown_param(string: &mut String, command: &str, param: &Param) {
    match param {
        Param::Item(item) => {
            let optional = match (item.optional(), item.default()) {
                (false, _) => String::new(),
                (true, None) => ", optional".to_string(),
                (true, Some(default)) => format!(", default `{default}`"),
            };
            write!(
                string,
                "- `{}`: {}{optional}",
                item.name(),
                markdown_type(item.typ()),
            )
            .expect("Failed to write to string");
            if let Some(desc) = item.description().filter(|d| !d.is_empty()) {
                write!(string, " - {}", markdown(command, desc))
                    .expect("Failed to write to string");
            }
            string.push('\n');
        }
        Param::Array(params) | Param::Infinite(params) => {
            for param in params {
                markdown_param(string, command, param);
            }
        }
    }
}

/// A type, linked to its page on the wiki.
fn markdown_type(value: &Value) -> String {
    let link = |text: &str, page: &str| format!("[{text}]({WIKI}{})", page.replace(' ', "_"));
    match value {
        Value::Unknown(_) => "Unknown".to_string(),
        Value::OneOf(values) => {
            let mut types: Vec<String> = Vec::new();
            for value in values {
                let typ = markdown_type(&value.typ);
                if !types.contains(&typ) {
                    types.push(typ);
                }
            }
            types.join(" or ")
        }
        Value::ArrayUnsized { value } if **value == Value::Anything => link("Array", "Array"),
        Value::ArrayUnsized { value } => {
            format!("{} of {}", link("Array", "Array"), markdown_type(value))
        }
        Value::ArraySized(elements) => {
            format!("{} {}", link("Array", "Array"), markdown_elements(elements))
        }
        Value::ArrayEmpty => format!("empty {}", link("Array", "Array")),
        Value::ArrayDate => link("Date", "Date"),
        Value::ArrayColorRgb => link("Color RGB", "Color"),
        Value::ArrayColorRgba => link("Color RGBA", "Color"),
        Value::HashMapUnknown | Value::HashMapKnownKeys(_) => link("HashMap", "HashMap"),
        Value::HashMapKey => link("HashMap Key", "HashMap"),
        Value::NumberEnum(values) => format!(
            "{} ({})",
            link("Number", "Number"),
            values
                .iter()
                .map(|v| format!("`{}`", v.value))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::NumberRange(min, max) => {
            format!("{} from {min} to {max}", link("Number", "Number"))
        }
        Value::StringEnum(values) => format!(
            "{} ({})",
            link("String", "String"),
            values
                .iter()
                .map(|v| format!("`\"{}\"`", v.value))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Position
        | Value::Position2d
        | Value::Position3d
        | Value::Position3dASL
        | Value::Position3dASLW
        | Value::Position3dATL
        | Value::Position3dAGL
        | Value::Position3dAGLS
        | Value::Position3dRelative
        | Value::Position3dWorld => link(&value.to_string(), "Position"),
        value => {
            let name = value.to_string();
            link(&name, &name)
        }
    }
}

fn markdown_elements(elements: &[ArraySizedElement]) -> String {
    let elements = elements
        .iter()
        .map(|element| {
            if element.name.is_empty() {
                markdown_type(&element.typ)
            } else {
                format!("`{}`: {}", element.name, markdown_type(&element.typ))
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("({elements})")
}

#[cfg(test)]
mod tests {
    use arma3_wiki::model::Arg;
    use hemtt_sqf::parser::database::Database;

    const SOURCE: &str = r#"Set variable to given value in the variable space of given element. Can be used to broadcast variables over the network.<br>\nTo remove a variable, set it to [[nil]] (see {{Link|#Example 5}}) - note that this does not work on [[Object]] and [[createLocation|scripted]] [[Location]] namespaces (the variable will be set to [[nil]] but will remain listed by [[allVariables]]).\n{{Feature|warning|\n[[missionNamespace]], [[uiNamespace]], [[parsingNamespace]] and [[profileNamespace]] variables '''cannot''' be named as commands - e.g <sqf inline>missionNamespace setVariable ["west", 123];</sqf> conflicts with the [[west]] command and will result in a {{hl|Reserved variable in expression}} error, [[west]] being a scripting command (other namespaces do not have such limitation).\nSee also [[:Category:Scripting Commands|all available script commands]].\n}}"#;

    #[test]
    fn markdown() {
        println!("{:?}", super::markdown("setVariable", SOURCE));
    }

    #[test]
    fn markdown_feature() {
        println!("{:?}", super::markdown_feature(SOURCE));
    }

    #[test]
    fn markdown_links() {
        assert_eq!(
            super::markdown_links("setVariable", "[[west]]"),
            "[west](https://community.bistudio.com/wiki/west)"
        );
        assert_eq!(
            super::markdown_links("setVariable", "[[createLocation|scripted]]"),
            "[scripted](https://community.bistudio.com/wiki/createLocation)"
        );
        assert_eq!(
            super::markdown_links("setVariable", "See {{Link|#Example 5}}"),
            "See [Example 5](https://community.bistudio.com/wiki/setVariable#Example_5)"
        );
        println!("{:?}", super::markdown_links("setVariable", SOURCE));
    }

    /// A link to a page with a space in its name must not break the URL.
    #[test]
    fn markdown_links_with_spaces() {
        assert_eq!(
            super::markdown_links("x", "[[Magic Variables]]"),
            "[Magic Variables](https://community.bistudio.com/wiki/Magic_Variables)"
        );
    }

    #[test]
    fn markdown_code() {
        assert_eq!(
            super::markdown_code("{{hl|Reserved variable in expression}}",),
            "`Reserved variable in expression`"
        );
        assert_eq!(
            super::markdown_code(
                "{{hl|Reserved variable in expression}}\n{{hl|Reserved variable in expression}}",
            ),
            "`Reserved variable in expression`\n`Reserved variable in expression`"
        );
        assert_eq!(
            super::markdown_code("<sqf>missionNamespace setVariable [\"west\", 123];</sqf>",),
            "```sqf\nmissionNamespace setVariable [\"west\", 123];\n```"
        );
        assert_eq!(
            super::markdown_code(
                "{{hl|Reserved variable in expression}}\n{{hl|Reserved variable in expression}}",
            ),
            "`Reserved variable in expression`\n`Reserved variable in expression`"
        );
    }

    #[test]
    fn command_hover() {
        let database = Database::a3(false);
        let hover = |name| {
            let command = database.wiki().commands().get(name).expect("exists");
            super::command_markdown(command, &database)
        };
        let set_variable = hover("setVariable");
        assert!(
            set_variable.contains("varspace setVariable [name, value, public]"),
            "{set_variable}"
        );
        let types = hover("setFuel");
        assert!(
            types.contains("[Number](https://community.bistudio.com/wiki/Number)"),
            "{types}"
        );
        let diag_log = hover("diag_log");
        assert!(diag_log.contains("wiki/diag_log"), "{diag_log}");
        assert!(!diag_log.contains("Custom Command"), "{diag_log}");
    }

    #[test]
    fn function_hover() {
        let database = Database::a3(false);
        let hover = |name| {
            let (package, function) = database.wiki().functions().find(name).expect("exists");
            super::function_markdown(package, function)
        };
        let cba = hover("cba_fnc_localevent");
        assert!(cba.contains("## CBA_fnc_localEvent"), "{cba}");
        assert!(cba.contains("`cba`"), "{cba}");
        assert!(cba.contains(" call CBA_fnc_localEvent"), "{cba}");
        let bis = hover("BIS_fnc_param");
        assert!(bis.contains("[BI Wiki]("), "{bis}");
    }

    #[test]
    fn argument_labels() {
        let item = |name: &str| Arg::Item(name.to_string());
        assert_eq!(super::argument_label(&item("unit")), "unit");
        assert_eq!(
            super::argument_label(&Arg::Array(vec![
                item("a"),
                Arg::Array(vec![item("b"), item("c")]),
                Arg::InfiniteFlat(vec![item("k"), item("v")]),
            ])),
            "[a, [b, c], k, v, ...]"
        );
    }
}
