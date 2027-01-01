//! Reads the comment at the start of a function's file

use std::sync::LazyLock;

use regex::Regex;

/// What a header says about a function
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// The name after `Function:`, only written in the style of CBA
    pub name: Option<String>,
    pub author: Option<String>,
    pub description: String,
    pub arguments: Vec<Argument>,
    pub returns: Option<Argument>,
    pub examples: String,
    /// Other mods are meant to use it
    pub public: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Argument {
    /// The index, or the name of the variable in the style of CBA
    pub name: String,
    pub description: String,
    pub types: Vec<String>,
    pub default: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Name,
    Author,
    Description,
    Arguments,
    Returns,
    Examples,
    Public,
}

static TITLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(function|authors?|description|arguments?|parameters?(?:\(s\))?|returns?(?:\s+values?)?|examples?|public)\s*:\s*(.*)$",
    )
    .expect("valid regex")
});
/// `0: Unit <OBJECT>`, or in the style of CBA `_unit - The unit <OBJECT>`
static ARGUMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(\d+)\s*:|(_\w+)\s*(?:[-:]|$))\s*(.*)$").expect("valid regex")
});
static TYPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*<([A-Za-z][^<>/]*)>").expect("valid regex"));
static DEFAULT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*\(\s*default\s*(?:[:=]|\bis\b)?\s*((?:[^()]|\([^()]*\))*)\)")
        .expect("valid regex")
});

impl Header {
    /// The header in `text`, if the file starts with a comment that is one
    pub fn parse(text: &str) -> Option<Self> {
        let lines = comment(text)?;
        let mut header = Self::default();
        let mut section = None;
        let mut author = String::new();
        let mut arguments = Vec::new();
        let mut returns = Vec::new();
        let mut examples = Vec::new();
        for line in &lines {
            let mut content = line.as_str();
            if let Some(title) = TITLE.captures(line) {
                let next = match title[1].to_lowercase().as_bytes() {
                    [b'f', ..] => Section::Name,
                    [b'a', b'u', ..] => Section::Author,
                    [b'd', ..] => Section::Description,
                    [b'r', ..] => Section::Returns,
                    [b'e', ..] => Section::Examples,
                    [b'p', b'u', ..] => Section::Public,
                    _ => Section::Arguments,
                };
                section = Some(next);
                content = title.get(2).map_or("", |rest| rest.as_str());
                if content.is_empty() {
                    continue;
                }
                match next {
                    Section::Author => {
                        // the description comes after the line with the author
                        content.trim().clone_into(&mut author);
                        section = Some(Section::Description);
                        continue;
                    }
                    Section::Public => {
                        let answer = content.trim().to_lowercase();
                        header.public = answer.starts_with("yes") || answer.starts_with("true");
                        continue;
                    }
                    _ => {}
                }
            }
            match section {
                // the description in a header without any titles before it
                None | Some(Section::Description) => {
                    header.description.push_str(content.trim());
                    header.description.push('\n');
                }
                Some(Section::Name) if header.name.is_none() => {
                    header.name = content.split_whitespace().next().map(ToString::to_string);
                }
                Some(Section::Author) if !content.trim().is_empty() => {
                    if !author.is_empty() {
                        author.push_str(", ");
                    }
                    author.push_str(content.trim().trim_end_matches(','));
                }
                Some(Section::Arguments) => arguments.push(content),
                Some(Section::Returns) => returns.push(content),
                Some(Section::Examples) => examples.push(content),
                Some(Section::Name | Section::Author | Section::Public) => {}
            }
        }
        // a comment, like a license, that says nothing about a function
        section?;
        header.author = (!author.is_empty()).then_some(author);
        header.description = header.description.trim().to_string();
        header.arguments = parse_arguments(&arguments);
        let returns = returns
            .iter()
            .map(|line| line.trim())
            .collect::<Vec<_>>()
            .join("\n");
        header.returns =
            (!is_none(&returns)).then(|| Argument::parse(String::new(), returns.trim()));
        header.examples = code(&examples);
        Some(header)
    }
}

impl Argument {
    fn parse(name: String, text: &str) -> Self {
        let default = DEFAULT
            .captures(text)
            .map(|found| found[1].trim().to_string())
            .filter(|default| !default.is_empty());
        let text = if default.is_some() {
            DEFAULT.replace(text, "").to_string()
        } else {
            text.to_string()
        };
        let types = TYPE
            .captures_iter(&text)
            .map(|found| found[1].trim().to_string())
            .collect();
        Self {
            name,
            description: TYPE.replace_all(&text, "").trim().to_string(),
            types,
            default,
        }
    }
}

/// The lines of the comment the file starts with, without its markers
fn comment(text: &str) -> Option<Vec<String>> {
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    // includes and line comments can be before it
    while rest.starts_with('#') || rest.starts_with("//") {
        rest = rest.split_once('\n')?.1.trim_start();
    }
    let (comment, _) = rest.strip_prefix("/*")?.split_once("*/")?;
    let lines = comment
        .lines()
        .map(|line| {
            let line = line.trim_end();
            let start = line.trim_start();
            // either ` * text`, or lines as they are
            start.strip_prefix('*').map_or(line, |text| {
                let text = text.trim_start_matches('*');
                text.strip_prefix(' ').unwrap_or(text)
            })
        })
        // lines that only separate
        .filter(|line| {
            !(line.trim().len() > 3 && line.trim().chars().all(|c| matches!(c, '-' | '=' | '*')))
        })
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    // headers that are indented as a whole
    let indent = lines
        .iter()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    Some(
        lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                if index == 0 {
                    line.trim_start()
                } else {
                    line.get(indent..).unwrap_or_default()
                }
                .to_string()
            })
            .collect(),
    )
}

fn parse_arguments(lines: &[&str]) -> Vec<Argument> {
    let mut arguments: Vec<(String, String)> = Vec::new();
    let mut base = 0;
    for line in lines {
        let indent = line.len() - line.trim_start().len();
        if let Some(found) = ARGUMENT.captures(line.trim_start())
            // `0: ` deeper is an element of an array
            && (arguments.is_empty() || indent <= base)
        {
            base = indent;
            let name = found.get(1).or_else(|| found.get(2));
            arguments.push((
                name.map_or("", |name| name.as_str()).to_string(),
                found[3].to_string(),
            ));
        } else if let Some((_, text)) = arguments.last_mut()
            && !line.trim().is_empty()
        {
            text.push('\n');
            text.push_str(line.trim());
        } else if arguments.is_empty() && !is_none(line) {
            // all of the argument, or words about them
            arguments.push((String::new(), line.trim().to_string()));
        }
    }
    arguments
        .into_iter()
        .map(|(name, text)| Argument::parse(name, &text))
        .collect()
}

fn is_none(text: &str) -> bool {
    let text = text.trim().trim_end_matches('.').to_lowercase();
    [
        "",
        "none",
        "nothing",
        "n/a",
        "-",
        "nil",
        "<none>",
        "none <none>",
    ]
    .contains(&text.as_str())
}

/// The examples, without the markers around them and the indentation they share
fn code(lines: &[&str]) -> String {
    let lines = lines
        .iter()
        .filter(|line| {
            let line = line.trim().to_lowercase();
            !(line.starts_with("(begin") || line == "(end)" || line == "(end example)")
        })
        .collect::<Vec<_>>();
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| line.get(indent..).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
        .trim_matches('\n')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::{Argument, Header};

    fn argument(name: &str, description: &str, types: &[&str], default: Option<&str>) -> Argument {
        Argument {
            name: name.to_string(),
            description: description.to_string(),
            types: types.iter().map(ToString::to_string).collect(),
            default: default.map(ToString::to_string),
        }
    }

    #[test]
    fn ace() {
        let header = Header::parse(
            r#"#include "..\script_component.hpp"
/*
 * Author: commy2, Someone
 * Checks if the unit can interact.
 * On two lines.
 *
 * Arguments:
 * 0: The player <OBJECT>
 * 1: Exceptions, or one <ARRAY or STRING> (default: [])
 *   0: Name <STRING>
 * 2: Text (optional) <STRING> (default: localize "STR_A")
 *
 * Return Value:
 * Can interact <BOOL>
 *
 * Example:
 * [bob, []] call ace_common_fnc_canInteractWith;
 * if (a) then {
 *     b
 * };
 *
 * Public: Yes
 */

params ["_unit"]; /* not this */"#,
        )
        .expect("a header");
        assert_eq!(
            header,
            Header {
                name: None,
                author: Some("commy2, Someone".to_string()),
                description: "Checks if the unit can interact.\nOn two lines.".to_string(),
                arguments: vec![
                    argument("0", "The player", &["OBJECT"], None),
                    argument(
                        "1",
                        "Exceptions, or one\n0: Name",
                        &["ARRAY or STRING", "STRING"],
                        Some("[]")
                    ),
                    argument(
                        "2",
                        "Text (optional)",
                        &["STRING"],
                        Some("localize \"STR_A\"")
                    ),
                ],
                returns: Some(argument("", "Can interact", &["BOOL"], None)),
                examples:
                    "[bob, []] call ace_common_fnc_canInteractWith;\nif (a) then {\n    b\n};"
                        .to_string(),
                public: true,
            }
        );
    }

    #[test]
    fn cba() {
        let header = Header::parse(
            r#"#include "script_component.hpp"
/* ----------------------------------------------------------------------------
Function: CBA_fnc_addEventHandler

Description:
    Registers an event handler.

Parameters:
    _eventName - Type of event to handle. <STRING>
    _eventFunc - Function to call, when
        the event is raised. <CODE>

Returns:
    None

Examples:
    (begin example)
        _id = ["test", {systemChat str _this}] call CBA_fnc_addEventHandler;
    (end)

Author:
    Spooner,
    commy2
---------------------------------------------------------------------------- */"#,
        )
        .expect("a header");
        assert_eq!(
            header,
            Header {
                name: Some("CBA_fnc_addEventHandler".to_string()),
                author: Some("Spooner, commy2".to_string()),
                description: "Registers an event handler.".to_string(),
                arguments: vec![
                    argument("_eventName", "Type of event to handle.", &["STRING"], None),
                    argument(
                        "_eventFunc",
                        "Function to call, when\nthe event is raised.",
                        &["CODE"],
                        None
                    ),
                ],
                returns: None,
                examples: "_id = [\"test\", {systemChat str _this}] call CBA_fnc_addEventHandler;"
                    .to_string(),
                public: false,
            }
        );
    }

    #[test]
    fn not_headers() {
        for text in [
            "",
            "params [\"_a\"];\n/*\n * Author: A\n */",
            "/* Copyright 2020 */",
            "/* Author: never closed",
            "// only\n// lines",
        ] {
            assert_eq!(Header::parse(text), None, "{text}");
        }
    }

    #[test]
    fn no_arguments() {
        for none in ["None", " None.", "Nothing", ""] {
            let header = Header::parse(&format!("/*\n * Author: A\n * B\n *\n * Arguments:\n * {none}\n *\n * Return Value:\n * {none}\n */"))
                .expect("a header");
            assert_eq!(header.arguments, vec![]);
            assert_eq!(header.returns, None);
        }
    }
}
