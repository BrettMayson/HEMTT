//! Strings that are run as code by the command they are passed to
//!
//! Like the condition of `configProperties`, or the statements of a waypoint. They are parsed as
//! code, so they can be checked like the rest of the file.

use std::{ops::Range, path::Path};

use hemtt_workspace::reporting::{CharIndex, Processed};

use super::{database::Database, lexer};
use crate::{BinaryCommand, Expression, Statements, StringWrapper, UnaryCommand};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
/// The code in a string
pub struct CodeString {
    /// Of the string, with the quotes
    span: Range<usize>,
    /// The code, or where it could not be parsed
    code: Result<Statements, Range<usize>>,
}

impl CodeString {
    #[must_use]
    pub const fn span(&self) -> &Range<usize> {
        &self.span
    }

    #[must_use]
    pub const fn code(&self) -> Option<&Statements> {
        match &self.code {
            Ok(statements) => Some(statements),
            Err(_) => None,
        }
    }

    #[must_use]
    /// Where the code could not be parsed
    pub const fn error(&self) -> Option<&Range<usize>> {
        match &self.code {
            Ok(_) => None,
            Err(span) => Some(span),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// When the code in a string runs
pub(crate) enum Runs {
    /// In the loop of the command, it can use the variables of the code around it
    Now,
    /// Once, before the command returns, it can use the variables of the code around it
    Once,
    /// At some other time, with only these local variables
    Later(&'static [&'static str]),
    /// The command has its own handling, like event handlers
    Elsewhere,
}

const ACTION: &[&str] = &["_target", "_originalTarget", "_actionId"];
const PLAYER: &[&str] = &["_id", "_uid", "_name", "_jip", "_owner", "_idstr"];

/// The arguments of a command that are code when they are a string
pub(crate) fn code_arguments(expression: &Expression) -> Vec<(&Expression, Runs)> {
    let (name, left, right) = match expression {
        Expression::UnaryCommand(UnaryCommand::Named(name), right, _) => (name, None, &**right),
        Expression::BinaryCommand(BinaryCommand::Named(name), left, right, _) => {
            (name, Some(&**left), &**right)
        }
        _ => return Vec::new(),
    };
    let elements = match right {
        Expression::Array(elements, _) => elements.as_slice(),
        _ => &[],
    };
    let at = |indexes: &[usize], runs: Runs| {
        indexes
            .iter()
            .filter_map(|index| Some((elements.get(*index)?, runs)))
            .collect::<Vec<_>>()
    };
    match (name.to_ascii_lowercase().as_str(), left) {
        ("configproperties", None) => at(&[1], Runs::Now),
        ("configclasses", Some(left)) => vec![(left, Runs::Now)],
        ("compile" | "compilefinal", None) => vec![(right, Runs::Elsewhere)],
        ("addmissioneventhandler" | "addmusiceventhandler" | "add3deneventhandler", None)
        | (
            "addeventhandler"
            | "addmpeventhandler"
            | "ctrladdeventhandler"
            | "displayaddeventhandler"
            | "addmissioneventhandler",
            Some(_),
        ) => at(&[1], Runs::Elsewhere),
        ("ingameuiseteventhandler", None)
        | ("ctrlseteventhandler" | "displayseteventhandler" | "menusetaction", Some(_)) => {
            at(&[1], Runs::Later(&[]))
        }
        ("oneachframe", None) => vec![(right, Runs::Later(&[]))],
        ("onplayerconnected" | "onplayerdisconnected", None) => {
            vec![(right, Runs::Later(PLAYER))]
        }
        ("onmapsingleclick", _) => {
            vec![(right, Runs::Later(&["_pos", "_units", "_shift", "_alt"]))]
        }
        ("setwaypointstatements", Some(_)) => at(&[0, 1], Runs::Later(&[])),
        ("settriggerstatements", Some(_)) => at(&[0, 1, 2], Runs::Later(&[])),
        // `type createUnit [position, group, init]`, the other syntax has an array in its place
        ("createunit", Some(_)) => at(&[2], Runs::Once),
        ("menusetaction", None) => at(&[2], Runs::Later(&[])),
        ("addaction", Some(_)) => {
            let mut arguments = at(&[7], Runs::Later(ACTION));
            // the script can also be a path
            arguments.extend(at(&[1], Runs::Later(&[])).into_iter().filter(
                |(script, _)| !matches!(script, Expression::String(script, _, _) if is_path(script)),
            ));
            arguments
        }
        _ => Vec::new(),
    }
}

fn is_path(script: &str) -> bool {
    Path::new(script.trim_end())
        .extension()
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("sqf") || extension.eq_ignore_ascii_case("sqs")
        })
}

/// Parse every string that is run as code
pub(crate) fn find(
    statements: &Statements,
    database: &Database,
    processed: &Processed,
) -> Vec<CodeString> {
    let mut found = Vec::new();
    for expression in statements.walk_expressions() {
        for (argument, _) in code_arguments(expression) {
            let Expression::String(content, span, wrapper) = argument else {
                continue;
            };
            if content.trim().is_empty() {
                continue;
            }
            let Some(positions) = positions(content, span, wrapper) else {
                continue;
            };
            let code = parse(content, span, &positions, database, processed);
            if let Ok(statements) = &code {
                found.extend(find(statements, database, processed));
            }
            found.push(CodeString {
                span: span.clone(),
                code,
            });
        }
    }
    found
}

/// Where each character of the string is in the file, and the end of the last one
///
/// Quotes in the string are doubled in the file, so the characters after them have moved. In a
/// string that is itself in a string they are doubled more than once, that is not supported.
fn positions(content: &str, span: &Range<usize>, wrapper: &StringWrapper) -> Option<Vec<usize>> {
    let mut positions = Vec::with_capacity(content.len() + 1);
    let mut position = span.start + 1;
    for c in content.chars() {
        positions.push(position);
        position += if wrapper.as_str().starts_with(c) {
            2
        } else {
            1
        };
    }
    positions.push(position);
    (position + 1 == span.end).then_some(positions)
}

fn parse(
    content: &str,
    span: &Range<usize>,
    positions: &[usize],
    database: &Database,
    processed: &Processed,
) -> Result<Statements, Range<usize>> {
    let in_file = |span: Range<usize>| {
        let last = positions.len() - 1;
        positions[span.start.min(last)]..positions[span.end.min(last)]
    };

    let index = CharIndex::new(content);
    let mut tokens = lexer::run(content, &index).map_err(|errors| {
        errors
            .first()
            .map_or_else(|| span.clone(), |error| in_file(error.span().clone()))
    })?;
    lexer::strip_comments(&mut tokens);
    lexer::strip_noop(&mut tokens);
    let tokens = tokens
        .into_iter()
        .map(|(token, span)| (token, in_file(span)))
        .collect::<Vec<_>>();
    super::run_for_tokens(database, processed, &tokens).map_err(|errors| {
        errors
            .first()
            .map(|error| error.span().clone())
            // the end of the code is the end of the file for the parser
            .filter(|error| error.end < span.end)
            .unwrap_or_else(|| span.clone())
    })
}
