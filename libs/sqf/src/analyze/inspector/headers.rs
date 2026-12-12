use arma3_wiki::model::{Param, Value};
use hemtt_common::config::InspectorOptions;
use hemtt_workspace::reporting::Processed;
use regex::{Match, Regex};
use std::sync::{Arc, OnceLock};
use tracing::trace;

use crate::analyze::inspector::function::Function;

const MAX_ARG_INDEX: usize = 100;
/// Tags to ignore inside <brackets> as they are just html
const IGNORE_TAGS_LOWER: &[&str] = &["br/", "&amp;", "&lt;", "&gt;"];
const IGNORE_UNUSED_LOWER: &[&str] = &["not used", "(unused"];
const OPTIONAL_LOWER: &[&str] = &["(optional", "(default", "(not used", "(unused"];

#[must_use]
pub(crate) fn extract_from_header(
    processed: &Processed,
    inspector_config: Option<&InspectorOptions>,
) -> Option<Arc<Function>> {
    let (re_header, re_arg_line) = get_regex(inspector_config?)?;
    for (path, source) in processed.sources() {
        let filename = path.filename().to_lowercase();
        if (filename.starts_with("fnc_") || filename.starts_with("fn_"))
            && let Some(funcname) = filename.strip_suffix(".sqf")
        {
            match match_header(source, funcname, &re_header, &re_arg_line) {
                Ok(header) => return Some(header),
                // possible todo: warn on bad header parse, but for now just ignore
                Err(HeaderError::NoMatch) => {
                    // #[cfg(debug_assertions)]
                    println!("DEBUG: no match for header in source: {filename}");
                }
                #[allow(unused_variables)]
                Err(e) => {
                    // #[cfg(debug_assertions)]
                    println!("DEBUG: error {e:?} matching header in source: {filename}");
                }
            }
        }
    }
    None
}

#[derive(Debug)]
enum HeaderError {
    NoMatch,
    ArgsNoMatch,
    ArgsBadIndex,
}

#[must_use]
fn match_value(input_low: &str) -> Option<Value> {
    fn str_to_type(input_low: &str) -> Value {
        if input_low.starts_with("array of ") {
            return Value::ArrayUnknown;
        }
        if input_low.contains(',') {
            // ToDo: could split on comma, but this tends to be used for array sub elements
            return Value::Anything;
        }
        match input_low {
            "any" | "anything" | "unknown" => Value::Anything,
            "array" | "vector" => Value::ArrayUnknown,
            "bool" | "boolean" => Value::Boolean,
            "code" => Value::Code,
            "config" => Value::Config,
            "control" => Value::Control,
            "display" => Value::Display,
            "group" => Value::Group,
            "hashmap" => Value::HashMapUnknown,
            "location" => Value::Location,
            "namespace" => Value::Namespace,
            "number" | "scalar" => Value::Number,
            "object" | "logic" => Value::Object,
            "side" => Value::Side,
            "string" | "text" => Value::String,
            "structuredtext" | "structured text" => Value::StructuredText,
            "nil" | "nothing" => Value::Nothing,
            _ => {
                trace!("header: unknown arg type '{input_low}'");
                Value::Anything
            }
        }
    }
    let re_arg_types = Regex::new(r"(?s)<(?<type>[^>]*)>").expect("valid regex");
    let captures = re_arg_types.captures_iter(input_low).collect::<Vec<_>>();
    let mut types = captures
        .iter()
        .flat_map(|c| {
            let type_str = c.name("type").expect("re").as_str();
            type_str.split(" or ").collect::<Vec<_>>()
        })
        .filter(|i| !IGNORE_TAGS_LOWER.contains(i))
        .map(str_to_type)
        .collect::<Vec<_>>();
    if types.is_empty() {
        return None;
    }
    if types.len() == 1 {
        return types.pop();
    }
    Some(Value::OneOf(
        types.into_iter().map(|t| (t, None)).collect::<Vec<_>>(),
    ))
}

fn parse_args(input: Option<Match<'_>>, re_arg_line: &Regex) -> Result<Vec<Param>, HeaderError> {
    let mut out = Vec::new();
    let input = input.ok_or(HeaderError::ArgsNoMatch)?.as_str();
    for line in input.lines() {
        let Some(caps) = re_arg_line.captures(line) else {
            if !out.is_empty() && (line.trim().is_empty() || line == " *") {
                break;
            }
            continue;
        };
        if let Some(m) = caps.name("index") {
            // regex has index, verify and pad if needed
            let Ok(arg_index) = m.as_str().parse::<usize>() else {
                return Err(HeaderError::ArgsBadIndex);
            };
            if arg_index < out.len() || arg_index > MAX_ARG_INDEX {
                return Err(HeaderError::ArgsBadIndex);
            }
            while out.len() < arg_index {
                out.push(Param::new(
                    format!("{}", out.len()),
                    Some("padding for skipped args".to_string()),
                    Value::Anything,
                    true,
                    None,
                    None,
                ));
            }
        }

        let arg_info = caps.name("info").map_or("#Unknown", |m| m.as_str()).trim();
        let arg_info_low = arg_info.to_lowercase();
        let arg_type = match_value(arg_info_low.as_str());
        let unused = IGNORE_UNUSED_LOWER.iter().any(|i| arg_info_low.contains(i));
        if arg_type.is_none() && !unused {
            // Possible ToDo emit header lint?
            println!("DEBUG: unknown arg type in info '{arg_info}@{line}'");
        }
        let arg_optional =
            arg_type.is_none() || unused || OPTIONAL_LOWER.iter().any(|i| arg_info_low.contains(i));
        let arg_type = arg_type.unwrap_or(Value::Anything);
        out.push(Param::new(
            format!("{}", out.len()),
            Some(arg_info.to_string()),
            arg_type,
            arg_optional,
            None,
            None,
        ));
    }
    Ok(out)
}
#[must_use]
fn parse_return(input: Option<Match<'_>>) -> Option<Value> {
    fn allow_array(v: Value) -> Value {
        match v {
            Value::ArrayUnknown => v,
            Value::OneOf(mut vec) => {
                if !vec.contains(&(Value::ArrayUnknown, None)) {
                    vec.push((Value::ArrayUnknown, None));
                }
                Value::OneOf(vec)
            }
            _ => Value::OneOf(vec![(v, None), (Value::ArrayUnknown, None)]),
        }
    }
    let input = input?.as_str().to_lowercase();
    let Some(value) = match_value(input.as_str()) else {
        if input.contains("none") || input.contains("nothing") {
            // "None" often used to indicate no useable return value (may not be explicitly nil)
            return Some(Value::Nothing);
        }
        return None;
    };
    // multiple return types are often for an array, so allow arrays to reduce false positives
    if let Value::OneOf(_) = &value {
        return Some(allow_array(value));
    }
    if input.contains("0: ") {
        return Some(allow_array(value));
    }
    Some(value)
}
#[must_use]
#[allow(dead_code)]
fn parse_example(input: Option<Match<'_>>) -> String {
    input.map_or_else(String::new, |m| m.as_str().to_string())
}
#[must_use]
#[allow(dead_code)]
fn parse_public(input: Option<Match<'_>>) -> bool {
    if let Some(input) = input {
        let s = input.as_str().to_lowercase();
        return s.contains("true") || s.contains("yes");
    }
    false
}
#[must_use]
#[allow(clippy::unnecessary_wraps)]
fn parse_function_name(input: &str, filename_low: &str) -> Option<String> {
    static RE_FUNC_FINDER: OnceLock<Regex> = OnceLock::new();
    debug_assert_eq!(filename_low, filename_low.to_lowercase());
    let re =
        RE_FUNC_FINDER.get_or_init(|| Regex::new(r"([\w\d_-]+_fnc_[\w\d_-]+)").expect("regex ok"));
    for cap in re.captures_iter(input) {
        let func_low = cap[1].to_lowercase();
        if func_low.ends_with(filename_low) {
            return Some(func_low);
        }
    }
    // don't know actual func name so use filename as a fallback
    // possible todo: look for examples that don't match the actual function name
    Some(format!("#{filename_low}"))
}
fn match_header(
    source: &str,
    filename: &str,
    re_header: &Regex,
    re_arg_line: &Regex,
) -> Result<Arc<Function>, HeaderError> {
    let Some(capture) = re_header.captures(source) else {
        return Err(HeaderError::NoMatch);
    };
    let args = parse_args(capture.name("arg"), re_arg_line)?;
    let ret = parse_return(capture.name("ret"));
    let name = parse_function_name(source, filename);
    let example = parse_example(capture.name("ex"));
    // let public = parse_public(capture.name("pub"));
    Ok(Arc::new(Function::new(name, ret, args, example)))
}
#[must_use]
fn get_regex_cba() -> (Regex, Regex) {
    static RE_HEADER: OnceLock<Regex> = OnceLock::new();
    static RE_ARG_LINE: OnceLock<Regex> = OnceLock::new();
    (RE_HEADER.get_or_init(|| {
        Regex::new(r"(?s)\/\*.*?Parameter[s]?:(?<arg>.+?)(?:Return[s]?:[\s\*]*(?<ret>.+?))?[\s\*]*(?:Examples:[\s\*]*(?<ex>.+?))?[\s\*]*(?:Public:(?<pub>.+?))?\*\/").expect("regex ok")
    }).clone(), RE_ARG_LINE.get_or_init(|| {
        Regex::new(r"^    _(?<info>.*)").expect("regex ok") // 4 spaces before _
    }).clone())
}
#[must_use]
fn get_regex_ace() -> (Regex, Regex) {
    static RE_HEADER: OnceLock<Regex> = OnceLock::new();
    static RE_ARG_LINE: OnceLock<Regex> = OnceLock::new();
    (RE_HEADER.get_or_init(|| {
        Regex::new(r"(?s)\/\*.*?Argument[s]?:(?<arg>.+?)(?:Return Value[s]?:[\s\*]*(?<ret>.+?))?[\s\*]*(?:Example:[\s\*]*(?<ex>.+?))?[\s\*]*(?:Public:(?<pub>.+?))?\*\/").expect("regex ok")
    }).clone(), RE_ARG_LINE.get_or_init(|| {
        Regex::new(r"\* (?<index>\d*):(?<info>.*)").expect("regex ok") // `* 0: description`
    }).clone())
}
// #[must_use]
// fn get_regex_clib() -> (Regex, Regex) {
//     static RE_HEADER: OnceLock<Regex> = OnceLock::new();
//     static RE_ARG_LINE: OnceLock<Regex> = OnceLock::new();
//     (RE_HEADER.get_or_init(|| {
//         Regex::new(r"(?s)\/\*.*?Parameter\(s\):(?<arg>.+?)(?:Return[s]?:[\s\*]*(?<ret>.+?))?[\s\*]*(?:Example[s]?:[\s\*]*(?<ex>.+?))?\*\/").expect("regex ok")
//     }), RE_ARG_LINE.get_or_init(|| {
//         Regex::new(r"    (?<index>\d*):(?<info>.*)").expect("regex ok") // `    0: description`
//     }))
// }

#[must_use]
fn get_regex(inspector_config: &InspectorOptions) -> Option<(Regex, Regex)> {
    let header_regex = inspector_config.header_regex();
    let header_line_regex = inspector_config.header_line_regex();

    match header_regex.to_lowercase().as_str() {
        "" => None,
        "ace" => Some(get_regex_ace()),
        "cba" => Some(get_regex_cba()),
        _ => {
            let header_re = Regex::new(header_regex).ok()?;
            let line_re = Regex::new(header_line_regex).ok()?;
            Some((header_re, line_re))
        }
    }
}

mod tests {
    #[test]
    pub fn test_header() {
        let options =
            hemtt_common::config::InspectorOptions::default().with_header_regex("ace".to_string());
        let (re_header, re_arg_line) = super::get_regex(&options).expect("regex for ace");
        let source = r#"
/*
 * Arguments:
 * 0: "test" <ARRAY>
 *
 * Return Value:
 * X <BOOLEAN>
 */
"#;
        let h = super::match_header(
            source,
            "fnc_test_header".to_lowercase().as_str(),
            &re_header,
            &re_arg_line,
        );
        println!("Header: {h:?}");
        assert!(h.is_ok_and(|h| {
            h.ret()
                .is_some_and(|r| r == &arma3_wiki::model::Value::Boolean)
                && h.params()
                    .first()
                    .is_some_and(|a| a.typ() == &arma3_wiki::model::Value::ArrayUnknown)
        }));
    }
}
