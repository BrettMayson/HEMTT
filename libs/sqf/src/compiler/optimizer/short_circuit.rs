//! Nests chains of short circuits, so a chain stops at the first condition that decides it
//!
//! ```sqf
//! a && {b} && {c}; // if a is false, the 2nd && still has to run
//! a && {b && {c}}; // if a is false, nothing else runs
//! ```
use std::ops::Range;

#[allow(unused_imports)]
use tracing::trace;

use crate::{BinaryCommand, Expression, Statement, Statements};

/// Commands that create variables in, name, or leave the scope they are used in
///
/// Nesting puts the next condition inside the scope of the one before it, so it would see those
/// variables, or be skipped when the scope is left.
const SCOPE_COMMANDS: [&str; 14] = [
    "params",
    "private",
    "import",
    "exitwith",
    "breakout",
    "breakto",
    "breakwith",
    "break",
    "continue",
    "continuewith",
    "scopename",
    "throw",
    "try",
    "catch",
];

impl Expression {
    /// Build `left op right`, moving `right` into the last block of `left` if it is a chain of the
    /// same command and it is safe to do so
    ///
    /// `op` must be `&&` or `||`
    #[must_use]
    pub(super) fn nest_short_circuit(
        op: &BinaryCommand,
        left: Self,
        right: Self,
        range: Range<usize>,
    ) -> Self {
        debug_assert!(matches!(op, BinaryCommand::And | BinaryCommand::Or));
        match (left, right) {
            (Self::BinaryCommand(left_op, first, middle, left_range), Self::Code(last))
                if left_op == *op
                    && matches!(&*middle, Self::Code(code) if code.is_lone_condition()) =>
            {
                let Self::Code(mut code) = *middle else {
                    unreachable!("checked to be code by the guard");
                };
                let Some(Statement::Expression(condition, condition_range)) = code.content.pop()
                else {
                    unreachable!("checked to be an expression by the guard");
                };
                #[cfg(debug_assertions)]
                trace!("optimizing [B:{}] chain => nested", op.as_str());
                // The block now contains commands from the rest of the chain
                code.span.end = code.span.end.max(last.span.end);
                code.content.push(Statement::Expression(
                    Self::nest_short_circuit(op, condition, Self::Code(last), range),
                    condition_range,
                ));
                Self::BinaryCommand(left_op, first, Box::new(Self::Code(code)), left_range)
            }
            (left, right) => {
                Self::BinaryCommand(op.clone(), Box::new(left), Box::new(right), range)
            }
        }
    }

    /// Does this use a command that affects the scope it is in, ignoring code blocks as they have their own
    #[must_use]
    fn affects_scope(&self) -> bool {
        let is_scope_command =
            |name: &str| SCOPE_COMMANDS.iter().any(|c| c.eq_ignore_ascii_case(name));
        match self {
            Self::NularCommand(command, _) => is_scope_command(command.as_str()),
            Self::UnaryCommand(command, right, _) => {
                is_scope_command(command.as_str()) || right.affects_scope()
            }
            Self::BinaryCommand(command, left, right, _) => {
                is_scope_command(command.as_str()) || left.affects_scope() || right.affects_scope()
            }
            Self::Array(items, _) | Self::ConsumableArray(items, _) => {
                items.iter().any(Self::affects_scope)
            }
            Self::Code(..)
            | Self::String(..)
            | Self::Number(..)
            | Self::Boolean(..)
            | Self::Variable(..) => false,
        }
    }
}

impl Statements {
    /// Is this a single expression that leaves nothing behind in its scope
    #[must_use]
    fn is_lone_condition(&self) -> bool {
        matches!(self.content.as_slice(), [Statement::Expression(condition, _)] if !condition.affects_scope())
    }
}
