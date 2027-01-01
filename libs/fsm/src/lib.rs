//! Checks `.fsm` files.
//!
//! They use the syntax of a config, with SQF in the strings. They are only
//! checked, the game loads them as they are.

use std::{ops::Range, sync::Arc};

use hemtt_common::config::{PreprocessorOptions, ProjectConfig};
use hemtt_config::{Class, Config, Item, Property, Str, Value};
use hemtt_preprocessor::Processor;
use hemtt_sqf::{
    analyze::{LintData, SqfReport},
    parser::database::Database,
};
use hemtt_workspace::{
    SourceDatabase, WorkspacePath,
    addons::Addon,
    lint::LintManager,
    reporting::{Code, Codes, CodesExt, Diagnostic, Processed, Severity},
};
use tracing::debug;

/// Properties of states and links that contain SQF
const CODE: [&str; 4] = ["init", "precondition", "condition", "action"];

#[must_use]
pub fn is_fsm(path: &WorkspacePath) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("fsm"))
}

#[derive(Default)]
/// The result of checking an FSM
pub struct Checked {
    pub codes: Codes,
    /// For each piece of SQF in the FSM
    pub reports: Vec<SqfReport>,
    /// The files that were included, also if it failed
    pub included: Vec<WorkspacePath>,
}

/// Check an FSM, and the SQF in it
///
/// # Errors
/// [`hemtt_preprocessor::Error`] if a file can't be read
pub fn check(
    entry: &WorkspacePath,
    project: Option<&ProjectConfig>,
    sources: &SourceDatabase,
    addon: &Arc<Addon>,
    database: &Arc<Database>,
    manager: Option<&Arc<LintManager<LintData>>>,
) -> Result<Checked, hemtt_preprocessor::Error> {
    let mut checked = Checked::default();
    // Can be rapified by another tool
    let source = match sources.source_for_path(entry) {
        Ok((_, source)) if !source.content().starts_with("\0raP") => source,
        _ => {
            debug!("skipping {}, it is not text", entry);
            return Ok(checked);
        }
    };
    let source = source.content();
    let default = PreprocessorOptions::default();
    let options = project.map_or(&default, ProjectConfig::preprocessor);
    let processed = match Processor::run_with_sources(entry, options, sources) {
        Ok(processed) => processed,
        Err((included, hemtt_preprocessor::Error::Code(code))) => {
            checked.codes.push(code);
            checked.included = included;
            return Ok(checked);
        }
        Err((_, e)) => return Err(e),
    };
    checked.included.clone_from(processed.included_files());
    // The lints for configs don't apply to these
    let config = match hemtt_config::parse(None, &processed) {
        Ok(config) => config,
        Err(errors) => {
            checked.codes.extend(errors);
            return Ok(checked);
        }
    };
    checked.codes.extend(config.errors().into_iter().cloned());
    if checked.codes.failed() {
        return Ok(checked);
    }
    let Some(fsm) = class(&config.config().0, "FSM") else {
        return Ok(checked);
    };
    check_states(fsm, &processed, &mut checked.codes);
    for code in code_strings(config.config()) {
        let Some(range) = original_range(code, entry, &processed) else {
            continue;
        };
        let Some(sqf) = only(source, range) else {
            continue;
        };
        let sources = SourceDatabase::new();
        sources.set_overlay(sources.file_id(entry), sqf, 0);
        let processed = match Processor::run_with_sources(entry, options, &sources) {
            Ok(processed) => processed,
            Err((_, hemtt_preprocessor::Error::Code(code))) => {
                checked.codes.push(code);
                continue;
            }
            Err((_, e)) => return Err(e),
        };
        let fragment = hemtt_sqf::check::check_fragment(
            &processed,
            project,
            addon,
            database.clone(),
            manager.cloned(),
        );
        checked.codes.extend(fragment.codes);
        checked.reports.extend(fragment.report);
    }
    Ok(checked)
}

fn class<'a>(properties: &'a [Property], name: &str) -> Option<&'a [Property]> {
    properties.iter().find_map(|property| match property {
        Property::Class(Class::Local {
            name: ident,
            properties,
            ..
        }) if ident.as_str().eq_ignore_ascii_case(name) => Some(properties.as_slice()),
        _ => None,
    })
}

fn classes(properties: &[Property]) -> impl Iterator<Item = (&str, &[Property])> {
    properties.iter().filter_map(|property| match property {
        Property::Class(Class::Local {
            name, properties, ..
        }) => Some((name.as_str(), properties.as_slice())),
        _ => None,
    })
}

fn string<'a>(properties: &'a [Property], key: &str) -> Option<&'a Str> {
    properties.iter().find_map(|property| match property {
        Property::Entry {
            name,
            value: Value::Str(value),
            ..
        } if name.as_str().eq_ignore_ascii_case(key) => Some(value),
        _ => None,
    })
}

/// Check that the states used by links, `initState` and `finalStates[]` exist
fn check_states(fsm: &[Property], processed: &Processed, codes: &mut Codes) {
    let states: Vec<(&str, &[Property])> =
        class(fsm, "States").into_iter().flat_map(classes).collect();
    let mut used: Vec<&Str> = Vec::new();
    used.extend(string(fsm, "initState"));
    for property in fsm {
        if let Property::Entry {
            name,
            value: Value::Array(array),
            ..
        } = property
            && name.as_str().eq_ignore_ascii_case("finalStates")
        {
            used.extend(array.items().iter().filter_map(|item| match item {
                Item::Str(state) => Some(state),
                _ => None,
            }));
        }
    }
    for (_, state) in &states {
        for (_, link) in class(state, "Links").into_iter().flat_map(classes) {
            used.extend(string(link, "to"));
        }
    }
    let names: Vec<&str> = states.iter().map(|(name, _)| *name).collect();
    for state in used {
        if !state.value().is_empty()
            && !names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(state.value()))
        {
            codes.push(Arc::new(UnknownState::new(state, &names, processed)));
        }
    }
}

/// All strings in the states and their links that contain SQF
fn code_strings(config: &Config) -> Vec<&Str> {
    let mut found = Vec::new();
    let states = class(&config.0, "FSM").and_then(|fsm| class(fsm, "States"));
    for (_, state) in states.into_iter().flat_map(classes) {
        let links = class(state, "Links").into_iter().flat_map(classes);
        for properties in std::iter::once(state).chain(links.map(|(_, link)| link)) {
            found.extend(
                CODE.iter()
                    .filter_map(|key| string(properties, key))
                    .filter(|code| !code.value().trim().is_empty()),
            );
        }
    }
    found
}

/// Where the content of a string is in the file, without its quotes
///
/// `None` if it's in another file, or comes from a macro
fn original_range(
    string: &Str,
    entry: &WorkspacePath,
    processed: &Processed,
) -> Option<Range<usize>> {
    let start = processed.mapping(string.span().start)?;
    let end = processed.mapping(string.span().end - 1)?;
    if start.was_macro() || end.was_macro() {
        return None;
    }
    for mapping in [start, end] {
        if processed.source(mapping.source())?.0 != *entry {
            return None;
        }
    }
    Some(start.original_start() + 1..end.original_start())
}

/// Blank out everything except for the string, so positions in the SQF are
/// also the positions in the file
///
/// Quotes are doubled inside of a string. Each pair is replaced by one quote
/// and a space, on the outer side of the string in the SQF.
///
/// Only the offsets stay the same, not the lines.
///
/// `None` if the range isn't the content of a string
fn only(source: &str, range: Range<usize>) -> Option<String> {
    let before = source.get(..range.start)?;
    let content = source.get(range.clone())?;
    let after = source.get(range.end..)?;
    if !before.ends_with('"') || !after.starts_with('"') {
        return None;
    }
    let mut out = blank(before);
    let mut chars = content.chars().peekable();
    let mut inside = false;
    while let Some(char) = chars.next() {
        if char != '"' {
            out.push(char);
            continue;
        }
        if chars.next_if_eq(&'"').is_none() {
            // Lines are joined with `" \n "`, the new line is needed to end comments
            let mut length = 1;
            for expected in ['\\', 'n', '"'] {
                while chars.next_if(char::is_ascii_whitespace).is_some() {
                    length += 1;
                }
                chars.next_if_eq(&expected)?;
                length += 1;
            }
            out.push('\n');
            out.push_str(&" ".repeat(length - 1));
            continue;
        }
        // A quote in a string of the SQF is doubled again
        let mut ahead = chars.clone();
        if inside && ahead.next() == Some('"') && ahead.next() == Some('"') {
            chars = ahead;
            out.push_str("\"\"  ");
            continue;
        }
        out.push_str(if inside { "\" " } else { " \"" });
        inside = !inside;
    }
    out.push_str(&blank(after));
    Some(out)
}

/// Replace everything except for new lines with spaces, keeping the length
fn blank(source: &str) -> String {
    source
        .bytes()
        .map(|byte| if byte == b'\n' { '\n' } else { ' ' })
        .collect()
}

pub struct UnknownState {
    state: String,
    similar: Vec<String>,
    diagnostic: Option<Diagnostic>,
}

impl Code for UnknownState {
    fn ident(&self) -> &'static str {
        "BFE1"
    }

    fn severity(&self) -> Severity {
        Severity::Warning
    }

    fn message(&self) -> String {
        format!("state `{}` does not exist in the FSM", self.state)
    }

    fn label_message(&self) -> String {
        "unknown state".to_string()
    }

    fn help(&self) -> Option<String> {
        if self.similar.is_empty() {
            None
        } else {
            Some(format!("did you mean `{}`?", self.similar.join("`, `")))
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl UnknownState {
    fn new(state: &Str, names: &[&str], processed: &Processed) -> Self {
        let mut code = Self {
            state: state.value().to_string(),
            similar: hemtt_common::similar_values(state.value(), names)
                .into_iter()
                .map(ToString::to_string)
                .collect(),
            diagnostic: None,
        };
        code.diagnostic = Diagnostic::from_code_processed(
            &code,
            state.span().start + 1..state.span().end - 1,
            processed,
        );
        code
    }
}

#[cfg(test)]
mod tests {
    use super::only;

    fn masked(source: &str) -> Option<String> {
        let start = source.find('"')? + 1;
        only(source, start..source.rfind('"')?)
    }

    #[test]
    fn keeps_positions() {
        let source = "é = \"\n_x = \"\"abc\"\";\";\n";
        let masked = masked(source).expect("is a string");
        assert_eq!(masked.len(), source.len());
        assert_eq!(masked, "      \n_x =  \"abc\" ;  \n");
    }

    #[test]
    fn quotes_in_strings() {
        assert_eq!(
            masked(r#"a = "b = """""""";";"#).as_deref(),
            Some(r#"     b =  """  " ;  "#)
        );
        assert_eq!(
            masked(r#"a = "b = """";";"#).as_deref(),
            Some(r#"     b =  "" ;  "#)
        );
    }

    #[test]
    fn joined_lines() {
        assert_eq!(
            masked(r#"a = "b; // c" \n "d";"#).as_deref(),
            Some("     b; // c\n     d  ")
        );
    }

    #[test]
    fn rejects_other_ranges() {
        assert_eq!(only("a = b;", 4..5), None);
        assert_eq!(masked("a = \"b\"c\";"), None);
    }
}
