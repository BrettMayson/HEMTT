//! Check calls to the project's own functions against their headers
//!
//! Files are checked in parallel, so a call can be seen before the function it
//! calls. Both are collected, and compared once every file has been checked.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::Range,
    sync::Arc,
};

use arma3_wiki::model::Function;
use hemtt_workspace::{WorkspacePath, addons::Addon, reporting::Processed};
use indexmap::IndexSet;

use super::{InvalidArgs, external_functions::match_arguments, game_value::GameValue, headers};
use crate::{Statements, parser::database::Database};

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
/// A call to a function that may be in the project
pub struct FunctionCall {
    /// Lowercase name of the function
    pub(super) name: String,
    pub(super) span: Range<usize>,
    pub(super) arguments: Vec<GameValue>,
}

impl FunctionCall {
    pub(super) fn new(name: String, span: Range<usize>, arguments: &IndexSet<GameValue>) -> Self {
        Self {
            name,
            span,
            arguments: arguments.iter().map(without_code).collect(),
        }
    }
}

/// Only the type matters for code, don't keep every block until the end
fn without_code(value: &GameValue) -> GameValue {
    match value {
        GameValue::Code(_) => GameValue::Code(None),
        GameValue::Array(Some(elements), typ) => GameValue::Array(
            Some(
                elements
                    .iter()
                    .map(|possible| {
                        possible
                            .iter()
                            .map(|(value, span)| (without_code(value), span.clone()))
                            .collect()
                    })
                    .collect(),
            ),
            typ.clone(),
        ),
        _ => value.clone(),
    }
}

#[derive(Debug, Clone)]
struct Header {
    addon: String,
    path: WorkspacePath,
    function: Arc<Function>,
}

#[derive(Debug, Clone)]
struct LocatedCall {
    path: WorkspacePath,
    range: Range<usize>,
    /// The name as it is written in the call
    name: String,
    call: FunctionCall,
}

#[derive(Debug, Clone, Default)]
/// The function headers of a project, and the calls that may be to them
pub struct ProjectFunctions {
    headers: Vec<Header>,
    calls: Vec<LocatedCall>,
}

/// A call that doesn't match the header of the function
pub(crate) struct InvalidCall {
    pub name: String,
    pub path: WorkspacePath,
    pub range: Range<usize>,
    pub variant: InvalidArgs,
    /// The file of the function
    pub header: WorkspacePath,
}

impl ProjectFunctions {
    #[must_use]
    /// Collect the header and the calls of a file
    pub(crate) fn from_file(
        statements: &Statements,
        processed: &Processed,
        addon: &Addon,
        database: &Database,
    ) -> Self {
        if !database.checks_project_functions() {
            return Self::default();
        }
        let headers = headers::extract_from_header(processed, database.inspector_config())
            .map(|(path, function)| Header {
                addon: addon.name().to_lowercase(),
                path,
                function,
            })
            .into_iter()
            .collect();
        let calls = statements
            .calls()
            .iter()
            .filter_map(|call| {
                let start = processed.mapping(call.span.start)?;
                let end = processed.mapping(call.span.end)?;
                Some(LocatedCall {
                    path: processed.source(start.source())?.0.clone(),
                    range: start.original_start()..end.original_start(),
                    name: processed.as_str().get(call.span.clone())?.to_string(),
                    call: call.clone(),
                })
            })
            .collect();
        Self { headers, calls }
    }

    /// Add what was collected from other files
    pub fn extend(&mut self, other: Self) {
        self.headers.extend(other.headers);
        self.calls.extend(other.calls);
    }

    #[must_use]
    /// Check every call to a function with a known header
    pub(crate) fn invalid_calls(&self, addons: &[Addon]) -> Vec<InvalidCall> {
        let headers = self.headers_by_name(addons);
        // a header can be included in several files, and code can be evaluated more than once
        let mut seen = BTreeSet::new();
        let mut invalid: Vec<InvalidCall> = self
            .calls
            .iter()
            .filter_map(|located| {
                let header = headers.get(&located.call.name)?;
                let arguments = located.call.arguments.iter().cloned().collect();
                let (is_match, expected) = match_arguments(&header.function, &arguments);
                if is_match || !seen.insert((located.path.as_str(), located.range.start)) {
                    return None;
                }
                Some(InvalidCall {
                    name: located.name.clone(),
                    path: located.path.clone(),
                    range: located.range.clone(),
                    variant: InvalidArgs::FuncTypeNotExpected {
                        expected: expected.into_iter().collect(),
                        found: located.call.arguments.clone(),
                        span: located.range.clone(),
                    },
                    header: header.path.clone(),
                })
            })
            .collect();
        invalid.sort_by(|a, b| {
            (a.path.as_str(), a.range.start).cmp(&(b.path.as_str(), b.range.start))
        });
        invalid
    }

    /// Find the name each header's function is called by
    ///
    /// A name that could be for several files is left out.
    fn headers_by_name(&self, addons: &[Addon]) -> BTreeMap<String, &Header> {
        let mut by_addon: HashMap<String, Vec<String>> = HashMap::new();
        for addon in addons {
            let data = addon.build_data().functions_defined();
            let defined = data.lock().expect("functions defined lock is poisoned");
            by_addon
                .entry(addon.name().to_lowercase())
                .or_default()
                .extend(defined.iter().map(|(name, _)| name.clone()));
        }
        let mut found: BTreeMap<String, Option<&Header>> = BTreeMap::new();
        for header in &self.headers {
            let Some(name) = function_name(header, &by_addon) else {
                continue;
            };
            found
                .entry(name)
                .and_modify(|existing| {
                    if existing.is_some_and(|existing| existing.path != header.path) {
                        *existing = None;
                    }
                })
                .or_insert(Some(header));
        }
        found
            .into_iter()
            .filter_map(|(name, header)| Some((name, header?)))
            .collect()
    }
}

/// The name of the function in a file, from where the addon defines it
fn function_name(header: &Header, defined: &HashMap<String, Vec<String>>) -> Option<String> {
    let filename = header.path.filename().to_lowercase();
    let stem = filename.strip_suffix(".sqf")?;
    let suffix = format!(
        "_fnc_{}",
        stem.strip_prefix("fnc_")
            .or_else(|| stem.strip_prefix("fn_"))?
    );
    // the name in the example of the header, `#` is for a header without one
    let example = header.function.name();
    let in_addon = defined.get(&header.addon).map(Vec::as_slice);
    let everywhere = || defined.values().flatten().collect::<Vec<_>>();
    for names in [in_addon.unwrap_or_default().iter().collect(), everywhere()] {
        let matching: BTreeSet<&String> = names
            .into_iter()
            .filter(|name| name.ends_with(&suffix))
            .collect();
        match matching.len() {
            0 => {}
            1 => return matching.first().map(ToString::to_string),
            _ => {
                return matching.into_iter().find(|name| *name == example).cloned();
            }
        }
    }
    (!example.starts_with('#')).then(|| example.to_string())
}
