use crate::analyze::inspector::{
    VarSource,
    game_value::GameValue,
    values::{NewerUsage, PositionMismatch, UnexpectedValue},
};
use std::{hash::Hash, ops::Range, vec};

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum Issue {
    InvalidArgs {
        command: String,
        span: Range<usize>,
        variant: InvalidArgs,
    },
    Undefined(String, Range<usize>, bool),
    Unused(String, VarSource, bool),
    Shadowed(String, Range<usize>),
    NotPrivate(String, Range<usize>),
    CountArrayComparison(bool, Range<usize>, String, Range<usize>),
    InvalidReturnType {
        variant: InvalidArgs,
    },
    CallingUserCode {
        span: Range<usize>,
        var: String,
        /// Saved in the profile of the player, instead of only kept while the game runs
        saved: bool,
    },
    MismatchedTypes {
        command: String,
        span: Range<usize>,
    },
    UnexpectedValue(UnexpectedValue),
    PositionMismatch(PositionMismatch),
    NewerUsage(NewerUsage),
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum InvalidArgs {
    TypeNotExpected {
        expected: Vec<GameValue>,
        found: Vec<GameValue>,
        span: Range<usize>,
    },
    DefaultDifferentType {
        expected: Vec<GameValue>,
        found: Vec<GameValue>,
        span: Range<usize>,
        default: Option<Range<usize>>,
    },
    NilResultUsed {
        found: Vec<GameValue>,
        span: Range<usize>,
    },
    ExpectedDifferentTypeHeader {
        expected: Vec<GameValue>,
        found: Vec<GameValue>,
        span: Range<usize>,
    },
    InvalidReturnType {
        expected: Vec<GameValue>,
        found: Vec<GameValue>,
        span: Range<usize>,
    },
    FuncTypeNotExpected {
        expected: Vec<GameValue>,
        found: Vec<GameValue>,
        span: Range<usize>,
    },
}

impl InvalidArgs {
    #[must_use]
    pub fn note(&self) -> String {
        let found = self.found_types();
        match self {
            Self::TypeNotExpected { .. } | Self::FuncTypeNotExpected { .. } => {
                format!(
                    "found    {}\nexpected {}",
                    GameValue::vec_to_string(&found, 2),
                    GameValue::vec_to_string(&self.expected_types(), 2)
                )
            }
            _ => {
                format!(
                    "found type{} was {}",
                    if self.found_types().len() > 1 {
                        "s"
                    } else {
                        ""
                    },
                    GameValue::vec_to_string(&found, 2)
                )
            }
        }
    }

    #[must_use]
    pub fn message(&self, command: &str) -> String {
        match self {
            Self::TypeNotExpected { .. } | Self::FuncTypeNotExpected { .. } => {
                format!("Invalid argument type for `{command}`")
            }
            Self::NilResultUsed { .. } => format!("Invalid argument (nil) for `{command}`"),
            Self::DefaultDifferentType { default, .. } => {
                if default.is_none() {
                    String::from(
                        "Default value is not an expected type for the parameter (from header)",
                    )
                } else {
                    String::from("Default value is not an expected type for the parameter")
                }
            }
            Self::ExpectedDifferentTypeHeader { .. } => {
                String::from("Expected value does not match (from Header)")
            }
            Self::InvalidReturnType { .. } => {
                String::from("Invalid function return type (from Header)")
            }
        }
    }

    #[must_use]
    pub fn label_message(&self) -> String {
        match self {
            Self::NilResultUsed { .. } => String::from("expected non-nil value"),
            Self::DefaultDifferentType { .. }
            | Self::ExpectedDifferentTypeHeader { .. }
            | Self::InvalidReturnType { .. } => {
                format!(
                    "expected {}",
                    GameValue::vec_to_string(&self.expected_types(), 2)
                )
            }
            Self::TypeNotExpected { .. } | Self::FuncTypeNotExpected { .. } => {
                String::from("type not expected")
            }
        }
    }

    #[must_use]
    pub fn found_types(&self) -> Vec<GameValue> {
        match self {
            Self::TypeNotExpected { found, .. }
            | Self::DefaultDifferentType { found, .. }
            | Self::ExpectedDifferentTypeHeader { found, .. }
            | Self::NilResultUsed { found, .. }
            | Self::InvalidReturnType { found, .. }
            | Self::FuncTypeNotExpected { found, .. } => found.clone(),
        }
    }

    #[must_use]
    pub fn expected_types(&self) -> Vec<GameValue> {
        match self {
            Self::NilResultUsed { .. } => vec![],
            Self::TypeNotExpected { expected, .. }
            | Self::DefaultDifferentType { expected, .. }
            | Self::ExpectedDifferentTypeHeader { expected, .. }
            | Self::InvalidReturnType { expected, .. }
            | Self::FuncTypeNotExpected { expected, .. } => expected.clone(),
        }
    }

    #[must_use]
    pub fn span(&self) -> Range<usize> {
        match self {
            Self::TypeNotExpected { span, .. }
            | Self::DefaultDifferentType { span, .. }
            | Self::ExpectedDifferentTypeHeader { span, .. }
            | Self::InvalidReturnType { span, .. }
            | Self::NilResultUsed { span, .. }
            | Self::FuncTypeNotExpected { span, .. } => span.clone(),
        }
    }
}
