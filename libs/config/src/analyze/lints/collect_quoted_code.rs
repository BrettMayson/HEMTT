use std::sync::Arc;

use hemtt_common::config::{LintConfig, ProjectConfig};
use hemtt_workspace::{
    addons::QuotedCode,
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Processed},
};

use crate::{Class, Config, Item, Property, Str, Value, analyze::LintData};

crate::analyze::lint!(LintCollectQuotedCode);

/// Variables that the game or a framework defines for the code
type ProvidedVariables = &'static [&'static str];

/// The variables provided to the code in an entry, from the lowercase name of the entry
///
/// `None` if an entry with that name is not known to be code
type CodeVariables = fn(&str) -> Option<ProvidedVariables>;

impl Lint<LintData> for LintCollectQuotedCode {
    fn display(&self) -> bool {
        false
    }
    fn ident(&self) -> &'static str {
        "collect_quoted_code"
    }
    fn sort(&self) -> u32 {
        0
    }
    fn description(&self) -> &'static str {
        "collect_quoted_code"
    }
    fn documentation(&self) -> &'static str {
        r"This should not be visible"
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }
    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

struct Runner;
impl LintRunner<LintData> for Runner {
    type Target = Config;
    fn run(
        &self,
        project: Option<&ProjectConfig>,
        _config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Config,
        data: &LintData,
    ) -> Vec<std::sync::Arc<dyn Code>> {
        let Some(processed) = processed else {
            return vec![];
        };
        let Some(project) = project else {
            return vec![];
        };
        let prefix = project.prefix().to_lowercase();
        for p in &target.0 {
            check_property(p, processed, data, code_variables_generic, &prefix);
        }
        vec![]
    }
}

fn check_property(
    property: &Property,
    processed: &Processed,
    data: &LintData,
    code_variables: CodeVariables,
    prefix: &str,
) {
    match property {
        Property::Class(Class::Local {
            name,
            parent: _,
            properties,
            err_missing_braces: _,
        }) => {
            let Some(code_variables) = code_variables_in_class(name.as_str(), code_variables)
            else {
                return;
            };
            for p in properties {
                check_property(p, processed, data, code_variables, prefix);
            }
        }
        Property::Entry {
            name,
            value: Value::Str(value),
            expected_array: _,
        } => {
            // based on entry name, see if there are variables provided to it
            // Some means the entry should always contain code
            // None means unknown, so look for a func call
            let name = name.as_str().to_lowercase();
            check_string(
                value,
                processed,
                data,
                prefix,
                code_variables(&name),
                event_name(&name),
            );
        }
        Property::Entry {
            name,
            value: Value::Array(array),
            expected_array: _,
        } => {
            let name = name.as_str().to_lowercase();
            let provided_variables = code_variables(&name);
            let event = event_name(&name);
            for item in &array.items {
                check_item(item, processed, data, prefix, provided_variables, event);
            }
        }
        _ => {}
    }
}
fn check_string(
    value: &Str,
    processed: &Processed,
    data: &LintData,
    prefix: &str,
    provided_variables: Option<ProvidedVariables>,
    event: Option<&str>,
) {
    let value_lower = value.value().to_lowercase();
    if value_lower.is_empty() || value_lower.starts_with("http") || value_lower.starts_with("$str")
    {
        return;
    }
    let is_code = is_project_func(&value_lower, prefix)
        || provided_variables.is_some()
        || (value_lower.contains("_fnc_") && value_lower.contains("call "));
    if !is_code && event.is_none() {
        return;
    }
    // the wiki knows if it is an event, it is not available here
    let event = if is_code { None } else { event };
    let range = value.span().clone();
    let Some((output, boundaries)) = decode(&processed.extract(&range)) else {
        return;
    };

    let processed = Arc::new(processed.select_sub_region(
        output,
        &boundaries,
        &range,
        provided_variables.unwrap_or_default(),
    ));
    data.quoted_code
        .lock()
        .expect("mutex")
        .push(QuotedCode::new(processed, event.map(str::to_string)));
}
fn check_item(
    item: &Item,
    processed: &Processed,
    data: &LintData,
    prefix: &str,
    provided_variables: Option<ProvidedVariables>,
    event: Option<&str>,
) {
    match item {
        Item::Str(str) => {
            check_string(str, processed, data, prefix, provided_variables, event);
        }
        Item::Array(array) => {
            for item in array {
                check_item(item, processed, data, prefix, provided_variables, event);
            }
        }
        _ => {}
    }
}
/// The event that an entry could be the handler of, `buttonclick` for `onbuttonclick`
#[must_use]
fn event_name(name_lower: &str) -> Option<&str> {
    name_lower
        .strip_prefix("on")
        .filter(|event| !event.is_empty())
}
#[must_use]
fn is_project_func(var_lower: &str, prefix: &str) -> bool {
    var_lower.starts_with(prefix) && var_lower.contains("_fnc_")
}
#[must_use]
/// The rules for the entries in a class, the same as `current` if it is not a special one
///
/// `None` if nothing in the class is SQF
fn code_variables_in_class(classname: &str, current: CodeVariables) -> Option<CodeVariables> {
    match classname.to_lowercase().as_str() {
        "eventhandlers" => Some(code_variables_event_handlers),
        // CBA XEH at root
        name if name.starts_with("extended_") && name.ends_with("_eventhandlers") => {
            Some(code_variables_event_handlers)
        }
        // on CfgVehicles
        "useractions" => Some(code_variables_user_actions),
        "ace_arsenal_stats" | "ace_arsenal_sorts" => Some(code_variables_ace_arsenal),
        // ACE Actions on CfgVehicles, Zeus at root
        "ace_actions" | "ace_selfactions" | "ace_zeusactions" | "ace_interaction_anims" => {
            Some(code_variables_ace_actions)
        }
        // ace-like - https://github.com/zen-mod/ZEN/blob/master/addons/context_menu/
        "zen_context_menu_actions" => Some(code_variables_zen),
        // 3den at root and Attributes on CfgVehicles
        "cfg3den" | "attributes" => Some(code_variables_3den),
        // MFD has simple expressions that will fail (e.g. `speed`)
        "mfd" => None,
        _ => Some(current),
    }
}
#[must_use]
fn code_variables_generic(name_lower: &str) -> Option<ProvidedVariables> {
    match name_lower {
        "action" => Some(&[]),
        _ => None,
    }
}
/// The names are of events, or anything for the events of displays
#[must_use]
fn code_variables_event_handlers(name_lower: &str) -> Option<ProvidedVariables> {
    match name_lower {
        // names of classes that do not get the event
        "exclude" => None,
        _ => Some(&[]),
    }
}
#[must_use]
fn code_variables_user_actions(name_lower: &str) -> Option<ProvidedVariables> {
    match name_lower {
        "statement" | "condition" => Some(&[]),
        _ => code_variables_generic(name_lower),
    }
}
#[must_use]
fn code_variables_ace_arsenal(name_lower: &str) -> Option<ProvidedVariables> {
    match name_lower {
        "statement" | "condition" | "textstatement" => Some(&[]),
        _ => code_variables_generic(name_lower),
    }
}
#[must_use]
fn code_variables_ace_actions(name_lower: &str) -> Option<ProvidedVariables> {
    match name_lower {
        "statement" | "condition" | "insertchildren" | "modifierfunction" => {
            Some(&["_target", "_player", "_actionParams"])
        }
        "position" | "positions" => Some(&["_target"]),
        _ => code_variables_generic(name_lower),
    }
}
#[must_use]
fn code_variables_3den(name_lower: &str) -> Option<ProvidedVariables> {
    match name_lower {
        "attributeload" | "attributesave" | "expression" => Some(&["_value"]),
        _ => code_variables_generic(name_lower),
    }
}
#[must_use]
fn code_variables_zen(name_lower: &str) -> Option<ProvidedVariables> {
    match name_lower {
        "statement" | "condition" | "insertchildren" | "modifierfunction" => Some(&[
            "_args",
            "_position",
            "_objects",
            "_groups",
            "_waypoints",
            "_markers",
            "_hoveredEntity",
        ]),
        _ => code_variables_generic(name_lower),
    }
}
/// Decode the source of a string like the parser does
///
/// Also returns the offset in the value for each character of the source, and for the end of it.
/// `None` if it is not a quoted string.
#[must_use]
fn decode(source: &str) -> Option<(String, Vec<usize>)> {
    let source: Vec<char> = source.chars().collect();
    // each character of the value, and where it is in the source
    let mut value: Vec<(usize, char)> = Vec::with_capacity(source.len());
    let mut offset = 0;
    loop {
        if source.get(offset) != Some(&'"') {
            return None;
        }
        offset += 1;
        let closing = loop {
            match (source.get(offset)?, source.get(offset + 1)) {
                ('"', Some('"')) => {
                    value.push((offset, '"'));
                    offset += 2;
                }
                ('"', _) => break offset,
                (c, _) => {
                    value.push((offset, *c));
                    offset += 1;
                }
            }
        };
        offset = skip_whitespace(&source, closing + 1);
        if offset >= source.len() {
            break;
        }
        // `"a" \n "b"` is a string with two lines
        if source.get(offset..offset + 2) != Some(&['\\', 'n']) {
            return None;
        }
        value.push((closing, '\n'));
        offset = skip_whitespace(&source, offset + 2);
    }

    // a line that ends with `\` continues on the next one
    let mut decoded: Vec<(usize, char)> = Vec::with_capacity(value.len());
    let mut rest = value.into_iter().peekable();
    while let Some((offset, c)) = rest.next() {
        if c == '\\' && rest.next_if(|(_, next)| *next == '\n').is_some() {
            continue;
        }
        decoded.push((offset, c));
    }

    let mut boundaries = Vec::with_capacity(source.len() + 1);
    let mut before = 0;
    for offset in 0..=source.len() {
        while decoded.get(before).is_some_and(|(from, _)| *from < offset) {
            before += 1;
        }
        boundaries.push(before);
    }
    Some((decoded.into_iter().map(|(_, c)| c).collect(), boundaries))
}

fn skip_whitespace(source: &[char], offset: usize) -> usize {
    source[offset..]
        .iter()
        .position(|c| !c.is_whitespace())
        .map_or(source.len(), |skipped| offset + skipped)
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn decodes() {
        for (source, value, boundaries) in [
            (r#""ab""#, "ab", vec![0, 0, 1, 2, 2]),
            (r#""""#, "", vec![0, 0, 0]),
            (r#""a""b""#, "a\"b", vec![0, 0, 1, 2, 2, 3, 3]),
            ("\"\u{fc}b\"", "\u{fc}b", vec![0, 0, 1, 2, 2]),
            (
                r#""a" \n "b""#,
                "a\nb",
                vec![0, 0, 1, 2, 2, 2, 2, 2, 2, 3, 3],
            ),
            ("\"a\\\nb\"", "ab", vec![0, 0, 1, 1, 1, 2, 2]),
        ] {
            assert_eq!(
                decode(source),
                Some((value.to_string(), boundaries)),
                "{source}"
            );
        }
    }

    #[test]
    fn not_a_string() {
        for source in ["", "a", "\"", "\"a", r#""a" "b""#, r#""a" \n"#] {
            assert_eq!(decode(source), None, "{source}");
        }
    }
}
