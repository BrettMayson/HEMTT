//! Adds a marker in front of statements, to find out which ones the game runs.

use std::{ops::Range, sync::Arc};

use crate::{
    BinaryCommand, Expression, NularCommand, Scalar, Statement, Statements, StringWrapper,
};

/// The variable in `uiNamespace` that is set once the marker `id` is reached
#[must_use]
pub fn marker_name(id: usize) -> String {
    format!("{MARKER_PREFIX}{id}")
}

/// What the names of the variables of markers start with
pub const MARKER_PREFIX: &str = "hemtt_cov_";

impl Statements {
    /// Adds a marker in front of every statement, also the ones in code in other statements.
    ///
    /// `marker` gives the id of the marker for the statement at an offset in the processed
    /// file, or `None` to leave it out. Statements after each other with the same id share one.
    ///
    /// Call it after [`Statements::optimize`], as the markers are in the way of that.
    #[must_use]
    pub fn with_markers(self, marker: &mut dyn FnMut(usize) -> Option<usize>) -> Self {
        let mut content = Vec::with_capacity(self.content.len() * 2);
        let mut last = None;
        for statement in self.content {
            // a switch has cases where others have statements, nothing is put between those
            if !is_case(&statement) {
                let id = marker(statement.span().start);
                if let Some(id) = id
                    && last != Some(id)
                {
                    content.push(mark(id, statement.span()));
                }
                last = id;
            }
            content.push(statement.with_markers(marker));
        }
        Self { content, ..self }
    }
}

impl Statement {
    fn with_markers(self, marker: &mut dyn FnMut(usize) -> Option<usize>) -> Self {
        match self {
            Self::AssignGlobal(name, expression, span) => {
                Self::AssignGlobal(name, expression.with_markers(marker), span)
            }
            Self::AssignLocal(name, expression, span) => {
                Self::AssignLocal(name, expression.with_markers(marker), span)
            }
            Self::Expression(expression, span) => {
                Self::Expression(expression.with_markers(marker), span)
            }
        }
    }
}

impl Expression {
    fn with_markers(self, marker: &mut dyn FnMut(usize) -> Option<usize>) -> Self {
        match self {
            Self::Code(code) => Self::Code(code.with_markers(marker)),
            Self::Array(items, span) => Self::Array(all(items, marker), span),
            Self::ConsumableArray(items, span) => Self::ConsumableArray(all(items, marker), span),
            Self::UnaryCommand(command, right, span) => {
                Self::UnaryCommand(command, Box::new(right.with_markers(marker)), span)
            }
            Self::BinaryCommand(command, left, right, span) => Self::BinaryCommand(
                command,
                Box::new(left.with_markers(marker)),
                Box::new(right.with_markers(marker)),
                span,
            ),
            Self::String(..)
            | Self::Number(..)
            | Self::Boolean(..)
            | Self::NularCommand(..)
            | Self::Variable(..) => self,
        }
    }
}

fn all(items: Vec<Expression>, marker: &mut dyn FnMut(usize) -> Option<usize>) -> Vec<Expression> {
    items
        .into_iter()
        .map(|item| item.with_markers(marker))
        .collect()
}

/// `case 1: {}`, `case 1;` or `default {}`
fn is_case(statement: &Statement) -> bool {
    let Statement::Expression(expression, _) = statement else {
        return false;
    };
    match expression {
        Expression::BinaryCommand(BinaryCommand::Associate, ..) => true,
        Expression::UnaryCommand(command, ..) => {
            let name = command.as_str();
            name.eq_ignore_ascii_case("case") || name.eq_ignore_ascii_case("default")
        }
        _ => false,
    }
}

/// `uiNamespace setVariable ["hemtt_cov_1", 1]`
///
/// The namespace is there before any mission is, and isn't cleared when one starts, so it
/// also works in preStart and preInit.
fn mark(id: usize, at: &Range<usize>) -> Statement {
    // somewhere that exists in the file, as the game wants to know where each command is
    #[allow(clippy::range_plus_one)]
    let span = at.start..at.start + 1;
    Statement::Expression(
        Expression::BinaryCommand(
            BinaryCommand::Named("setvariable".to_string()),
            Box::new(Expression::NularCommand(
                NularCommand {
                    name: "uinamespace".to_string(),
                },
                span.clone(),
            )),
            // nothing can change it, so one is enough for every time it is reached
            Box::new(Expression::ConsumableArray(
                vec![
                    Expression::String(
                        Arc::from(marker_name(id)),
                        span.clone(),
                        StringWrapper::DoubleQuote,
                    ),
                    Expression::Number(Scalar(1.0), span.clone()),
                ],
                span.clone(),
            )),
            span.clone(),
        ),
        span,
    )
}
