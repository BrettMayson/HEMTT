//! Writes what headers say as Markdown

use std::fmt::Write;

use super::{Function, header::Argument};

/// All pages combined into one Markdown document
pub fn singlepage(project: &str, pages: &[(String, Vec<Function>)]) -> String {
    let mut out = format!("# Functions of {}\n\n", escape(project));
    for (addon_name, functions) in pages {
        out.push_str(&addon(addon_name, functions));
    }
    out
}

/// The page with a list of the addons
pub fn index(project: &str, pages: &[(String, Vec<Function>)]) -> String {
    let mut out = format!("# Functions of {}\n\n", escape(project));
    out.push_str("| Addon | Functions |\n|---|---|\n");
    for (addon, functions) in pages {
        writeln!(
            out,
            "| [{}]({addon}.md) | {} |",
            escape(addon),
            functions.len()
        )
        .expect("writing to a string");
    }
    out
}

/// The page of one addon
pub fn addon(name: &str, functions: &[Function]) -> String {
    let mut out = format!("# {}\n\n", escape(name));
    out.push_str("| Function | Description |\n|---|---|\n");
    for Function { name, header, .. } in functions {
        let first = header.description.lines().next().unwrap_or_default();
        writeln!(
            out,
            "| [`{name}`](#{}) | {} |",
            name.to_lowercase(),
            cell(first)
        )
        .expect("writing to a string");
    }
    for entry in functions {
        out.push('\n');
        out.push_str(&function(entry));
    }
    out
}

fn function(Function { name, file, header }: &Function) -> String {
    let mut parts = vec![format!("## `{name}`")];
    if !header.description.is_empty() {
        let lines = header.description.lines().map(escape).collect::<Vec<_>>();
        parts.push(lines.join("\n"));
    }
    parts.push(if header.arguments.is_empty() {
        "**Arguments:** none".to_string()
    } else {
        format!("**Arguments**\n\n{}", arguments(&header.arguments))
    });
    parts.push(header.returns.as_ref().map_or_else(
        || "**Return value:** none".to_string(),
        |returns| {
            let types = types(returns);
            let text = cell(&returns.description);
            let space = if types.is_empty() || text.is_empty() {
                ""
            } else {
                " "
            };
            format!("**Return value:** {text}{space}{types}")
        },
    ));
    if !header.examples.is_empty() {
        parts.push(format!("**Example**\n\n```sqf\n{}\n```", header.examples));
    }
    let mut about = Vec::new();
    if header.public {
        about.push("Public".to_string());
    }
    if let Some(author) = &header.author {
        about.push(format!("By {}", escape(author)));
    }
    about.push(format!("`{file}`"));
    parts.push(about.join(" · "));
    parts.join("\n\n") + "\n"
}

fn arguments(arguments: &[Argument]) -> String {
    let defaults = arguments.iter().any(|argument| argument.default.is_some());
    let mut out = String::from("| | Description | Type |");
    out.push_str(if defaults { " Default |\n" } else { "\n" });
    out.push_str(if defaults {
        "|---|---|---|---|"
    } else {
        "|---|---|---|"
    });
    for argument in arguments {
        let name = if argument.name.starts_with('_') {
            inline_code(&argument.name)
        } else {
            argument.name.clone()
        };
        write!(
            out,
            "\n| {name} | {} | {} |",
            cell(&argument.description),
            types(argument)
        )
        .expect("writing to a string");
        if defaults {
            let default = argument.default.as_deref().map(inline_code);
            write!(out, " {} |", default.unwrap_or_default()).expect("writing to a string");
        }
    }
    out
}

fn types(argument: &Argument) -> String {
    argument
        .types
        .iter()
        .map(|name| inline_code(name))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Code in a line of text or a cell of a table
fn inline_code(code: &str) -> String {
    let code = code.replace('\n', " ").replace('|', "\\|");
    if code.contains('`') {
        format!("`` {code} ``")
    } else {
        format!("`{code}`")
    }
}

/// Text in one line, as a table needs
fn cell(text: &str) -> String {
    text.lines()
        .map(|line| escape(line.trim()))
        .collect::<Vec<_>>()
        .join("<br>")
}

/// Text that is shown as it is. What is between backticks already is code.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut code = false;
    let closes = text.matches('`').count().is_multiple_of(2);
    for c in text.chars() {
        match c {
            '`' if closes => {
                code = !code;
                out.push(c);
            }
            '|' => out.push_str("\\|"),
            '<' if !code => out.push_str("&lt;"),
            '*' | '_' | '[' | ']' | '\\' | '#' | '`' if !code => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{addon, cell, escape, index, inline_code, singlepage};
    use crate::commands::docs::{Function, header::Header};

    fn heal() -> Function {
        let text = "/*\n * Author: ABE\n * Heals a <unit>.\n * All of it.\n *\n * Arguments:\n * 0: Unit | group <OBJECT or GROUP>\n * 1: How much <NUMBER> (default: 1)\n *\n * Return Value:\n * Healed <BOOL>\n *\n * Example:\n * [player] call abe_main_fnc_heal\n *\n * Public: Yes\n */";
        Function {
            name: "abe_main_fnc_heal".to_string(),
            file: "addons/main/functions/fnc_heal.sqf".to_string(),
            header: Header::parse(text).expect("a header"),
        }
    }

    #[test]
    fn pages() {
        insta::assert_snapshot!(addon("main", &[heal()]));
        insta::assert_snapshot!(index("ABE", &[("main".to_string(), vec![heal()])]));
    }

    #[test]
    fn single_page() {
        let page = singlepage("ABE", &[("main".to_string(), vec![heal()])]);
        assert!(page.starts_with("# Functions of ABE\n\n"));
        assert!(page.contains("# main\n\n"));
        assert!(page.contains("## `abe_main_fnc_heal`"));
    }

    #[test]
    fn escapes() {
        assert_eq!(
            escape("a_b *c* `d_e` <f> [g]|"),
            "a\\_b \\*c\\* `d_e` &lt;f> \\[g\\]\\|"
        );
        assert_eq!(escape("it` is"), "it\\` is");
        assert_eq!(cell("a\n b_c"), "a<br>b\\_c");
        assert_eq!(inline_code("a || b"), "`a \\|\\| b`");
        assert_eq!(inline_code("`a"), "`` `a ``");
    }
}
