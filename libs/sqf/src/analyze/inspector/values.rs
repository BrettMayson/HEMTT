//! Check the values of arguments against everything the wiki says about them
//!
//! Types are checked by [`GameValue::match_set_to_param`], this looks at what is
//! left once those match: values written in the code that aren't one of the
//! allowed ones, positions of another kind, and what is newer than the command.

use std::ops::Range;

use arma3_wiki::model::{
    NumberEnumValue, OneOfValue, Param, ParamItem, Since, StringEnumValue, Syntax, Value, Version,
};
use indexmap::IndexSet;

use super::{
    Inspector, Issue,
    game_value::{ArrayType, GameValue},
};
use crate::{Expression, UnaryCommand};

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
/// The values an argument can have
pub enum AllowedValues {
    Strings(Vec<String>),
    /// Numbers, and what they mean
    Numbers(Vec<(i32, Option<String>)>),
    Range(i32, i32),
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
/// A value in the code that the argument can't have
pub struct UnexpectedValue {
    pub command: String,
    pub argument: String,
    pub value: Expression,
    pub allowed: AllowedValues,
    /// Where the value is used, when it isn't written in the arguments but
    /// in what was assigned to them, as `_mode` in `private _mode = "BLEU";
    /// _group setCombatMode _mode`
    pub used: Option<Range<usize>>,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
/// A position of one kind where another is expected
pub struct PositionMismatch {
    pub command: String,
    pub expected: PositionKind,
    pub found: PositionKind,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
/// Something that was added to a command after the command itself
pub struct NewerUsage {
    pub command: String,
    pub usage: Usage,
    pub version: Version,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum Usage {
    /// This way of calling the command
    Syntax,
    Argument(String),
    /// A type of an argument
    Type(String),
    /// A value of an argument
    Value(String),
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum PositionKind {
    Agl,
    Asl,
    Aslw,
    Atl,
    Relative,
    World,
}

impl PositionKind {
    const fn from_array_type(typ: &ArrayType) -> Option<Self> {
        Some(match typ {
            ArrayType::Color => return None,
            ArrayType::PosAGL => Self::Agl,
            ArrayType::PosASL => Self::Asl,
            ArrayType::PosASLW => Self::Aslw,
            ArrayType::PosATL => Self::Atl,
            ArrayType::PosWorld => Self::World,
            ArrayType::PosRelative => Self::Relative,
        })
    }

    const fn from_wiki(value: &Value) -> Option<Self> {
        Some(match value {
            Value::Position3dAGL | Value::Position3dAGLS => Self::Agl,
            Value::Position3dASL => Self::Asl,
            Value::Position3dASLW => Self::Aslw,
            Value::Position3dATL => Self::Atl,
            Value::Position3dRelative => Self::Relative,
            Value::Position3dWorld => Self::World,
            _ => return None,
        })
    }

    /// Positions with the same origin are close enough to be used for each other
    /// on purpose, `ATL` and `AGL` are the same over land
    const fn is_compatible(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Agl | Self::Atl, Self::Agl | Self::Atl)
                | (
                    Self::Asl | Self::Aslw | Self::World,
                    Self::Asl | Self::Aslw | Self::World
                )
                | (Self::Relative, Self::Relative)
        )
    }

    #[must_use]
    /// What the third number of the position is relative to
    pub const fn description(self) -> &'static str {
        match self {
            Self::Agl => "height above the ground, or the waves",
            Self::Asl => "height above sea level",
            Self::Aslw => "height above the waves",
            Self::Atl => "height above the terrain",
            Self::Relative => "offset from an object",
            Self::World => "height above sea level, of the center of an object",
        }
    }

    #[must_use]
    /// The command that converts to another kind of position
    pub const fn conversion_to(self, to: Self) -> Option<&'static str> {
        Some(match (self, to) {
            (Self::Agl, Self::Asl | Self::World) => "AGLToASL",
            (Self::Atl, Self::Asl | Self::World) => "ATLToASL",
            (Self::Asl | Self::World, Self::Agl) => "ASLToAGL",
            (Self::Asl | Self::World, Self::Atl) => "ASLToATL",
            _ => return None,
        })
    }
}

impl std::fmt::Display for PositionKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Agl => "PositionAGL",
            Self::Asl => "PositionASL",
            Self::Aslw => "PositionASLW",
            Self::Atl => "PositionATL",
            Self::Relative => "PositionRelative",
            Self::World => "PositionWorld",
        })
    }
}

/// An argument in the code, and what the inspector knows it can be
#[derive(Clone, Copy)]
pub struct Argument<'a> {
    pub expression: &'a Expression,
    pub set: &'a IndexSet<GameValue>,
}

/// What was found when reading the arguments as one of the syntaxes
#[derive(Default)]
struct Findings {
    values: Vec<UnexpectedValue>,
    positions: Vec<PositionMismatch>,
    newer: Vec<NewerUsage>,
}

impl Findings {
    /// The fewer the better, the syntax with the least is the one that was meant
    fn rank(&self) -> (usize, usize, (u8, u8)) {
        let newest = self
            .newer
            .iter()
            .map(|usage| (usage.version.major(), usage.version.minor()))
            .max()
            .unwrap_or_default();
        (self.values.len(), self.positions.len(), newest)
    }

    fn extend(&mut self, other: Self) {
        self.values.extend(other.values);
        self.positions.extend(other.positions);
        self.newer.extend(other.newer);
    }
}

impl Inspector<'_> {
    /// Check the arguments of a command or function that match the types of `syntaxes`
    pub(super) fn check_values(
        &mut self,
        command: &str,
        since: Option<&Since>,
        syntaxes: &[&Syntax],
        left: Option<Argument>,
        right: Option<Argument>,
        span: &Range<usize>,
    ) {
        let checker = Checker {
            command,
            since: since.and_then(Since::arma_3).copied(),
        };
        let Some(best) = syntaxes
            .iter()
            .map(|syntax| {
                let mut findings = Findings::default();
                checker.newer(syntax.since(), Usage::Syntax, span.clone(), &mut findings);
                for (param, argument) in [(syntax.left(), left), (syntax.right(), right)] {
                    if let (Some(param), Some(argument)) = (param, argument) {
                        checker.param(param, argument, &mut findings);
                    }
                }
                findings
            })
            .min_by_key(Findings::rank)
        else {
            return;
        };
        for value in best.values {
            self.error_insert(Issue::UnexpectedValue(value));
        }
        for position in best.positions {
            self.error_insert(Issue::PositionMismatch(position));
        }
        for usage in best.newer {
            self.error_insert(Issue::NewerUsage(usage));
        }
    }
}

struct Checker<'a> {
    command: &'a str,
    since: Option<Version>,
}

impl Checker<'_> {
    /// Note something that is newer than the command, which has its own lint
    fn newer(
        &self,
        since: Option<&Since>,
        usage: Usage,
        span: Range<usize>,
        findings: &mut Findings,
    ) {
        if let Some(version) = since.and_then(Since::arma_3)
            && self.since.is_none_or(|since| since < *version)
        {
            findings.newer.push(NewerUsage {
                command: self.command.to_string(),
                usage,
                version: *version,
                span,
            });
        }
    }

    fn param(&self, param: &Param, argument: Argument, findings: &mut Findings) {
        match param {
            Param::Item(item) => self.item(item, argument, findings),
            Param::Array(params) => {
                for (index, (expression, set)) in elements(argument).into_iter().enumerate() {
                    let argument = Argument {
                        expression,
                        set: &set,
                    };
                    match params.get(index) {
                        Some(Param::Infinite(_)) | None => break,
                        Some(param) => self.param(param, argument, findings),
                    }
                }
            }
            // several repeating items can be written in two ways, see `match_repeated`
            Param::Infinite(params) => {
                if let [param] = params.as_slice() {
                    for (expression, set) in elements(argument) {
                        let argument = Argument {
                            expression,
                            set: &set,
                        };
                        self.param(param, argument, findings);
                    }
                }
            }
        }
    }

    fn item(&self, item: &ParamItem, argument: Argument, findings: &mut Findings) {
        self.newer(
            item.since(),
            Usage::Argument(item.name().to_string()),
            argument.expression.full_span(),
            findings,
        );
        self.value(item.typ(), item.name(), argument, findings);
    }

    fn value(&self, value: &Value, name: &str, argument: Argument, findings: &mut Findings) {
        let Argument { expression, set } = argument;
        match value {
            Value::OneOf(types) => self.one_of(types, name, argument, findings),
            Value::StringEnum(allowed) => {
                for (value, used) in known(argument) {
                    self.string(allowed, name, value, used, findings);
                }
            }
            Value::NumberEnum(allowed) => {
                for (value, used) in known(argument) {
                    self.number(allowed, name, value, used, findings);
                }
            }
            Value::NumberRange(min, max) => {
                for (value, used) in known(argument) {
                    if let Some(number) = literal_number(value)
                        && !(f64::from(*min)..=f64::from(*max)).contains(&f64::from(number))
                    {
                        findings.values.push(UnexpectedValue {
                            command: self.command.to_string(),
                            argument: name.to_string(),
                            value: value.clone(),
                            allowed: AllowedValues::Range(*min, *max),
                            used,
                        });
                    }
                }
            }
            Value::ArrayUnsized { value } => {
                for (expression, set) in elements(argument) {
                    let argument = Argument {
                        expression,
                        set: &set,
                    };
                    self.value(value, name, argument, findings);
                }
            }
            Value::ArraySized(types) => {
                for ((expression, set), element) in elements(argument).into_iter().zip(types) {
                    let name = if element.name.is_empty() {
                        name
                    } else {
                        &element.name
                    };
                    let argument = Argument {
                        expression,
                        set: &set,
                    };
                    self.newer(
                        element.since.as_ref(),
                        Usage::Argument(name.to_string()),
                        expression.full_span(),
                        findings,
                    );
                    self.value(&element.typ, name, argument, findings);
                }
            }
            _ => {
                if let Some(expected) = PositionKind::from_wiki(value)
                    && let Some(found) = position_kind(set)
                    && !expected.is_compatible(found)
                {
                    findings.positions.push(PositionMismatch {
                        command: self.command.to_string(),
                        expected,
                        found,
                        span: expression.full_span(),
                    });
                }
            }
        }
    }

    fn one_of(
        &self,
        types: &[OneOfValue],
        name: &str,
        argument: Argument,
        findings: &mut Findings,
    ) {
        let best = types
            .iter()
            .filter(|one| {
                argument
                    .set
                    .iter()
                    .any(|value| value.matches_wiki_value(&one.typ))
            })
            .map(|one| {
                let mut findings = Findings::default();
                // the type of a variable may have been checked in a way the inspector missed
                if !matches!(argument.expression, Expression::Variable(..)) {
                    let found: Vec<_> = argument.set.iter().cloned().collect();
                    self.newer(
                        one.since.as_ref(),
                        Usage::Type(GameValue::vec_to_string(&found, 0)),
                        argument.expression.full_span(),
                        &mut findings,
                    );
                }
                self.value(&one.typ, name, argument, &mut findings);
                findings
            })
            .min_by_key(Findings::rank);
        if let Some(best) = best {
            findings.extend(best);
        }
    }

    fn string(
        &self,
        allowed: &[StringEnumValue],
        name: &str,
        expression: &Expression,
        used: Option<Range<usize>>,
        findings: &mut Findings,
    ) {
        let Expression::String(text, span, _) = expression else {
            return;
        };
        // commands that have a default use it for an empty string
        if text.is_empty() {
            return;
        }
        if let Some(value) = allowed
            .iter()
            .find(|value| value.value.eq_ignore_ascii_case(text))
        {
            if used.is_some() {
                return;
            }
            self.newer(
                value.since.as_ref(),
                Usage::Value(format!("\"{}\"", value.value)),
                span.clone(),
                findings,
            );
            return;
        }
        findings.values.push(UnexpectedValue {
            command: self.command.to_string(),
            argument: name.to_string(),
            value: expression.clone(),
            allowed: AllowedValues::Strings(allowed.iter().map(|v| v.value.clone()).collect()),
            used,
        });
    }

    fn number(
        &self,
        allowed: &[NumberEnumValue],
        name: &str,
        expression: &Expression,
        used: Option<Range<usize>>,
        findings: &mut Findings,
    ) {
        let Some(number) = literal_number(expression) else {
            return;
        };
        if let Some(value) = allowed
            .iter()
            .find(|value| (f64::from(value.value) - f64::from(number)).abs() < f64::EPSILON)
        {
            if used.is_some() {
                return;
            }
            self.newer(
                value.since.as_ref(),
                Usage::Value(value.value.to_string()),
                expression.full_span(),
                findings,
            );
            return;
        }
        if is_combination(number, allowed) {
            return;
        }
        findings.values.push(UnexpectedValue {
            command: self.command.to_string(),
            argument: name.to_string(),
            value: expression.clone(),
            allowed: AllowedValues::Numbers(
                allowed.iter().map(|v| (v.value, v.desc.clone())).collect(),
            ),
            used,
        });
    }
}

/// Flags such as `1, 2, 4, 8` can be added together
#[allow(clippy::cast_possible_truncation)]
fn is_combination(number: f32, allowed: &[NumberEnumValue]) -> bool {
    let flags = || allowed.iter().map(|v| v.value).filter(|v| *v > 0);
    // `0, 1, 2` is a list of choices
    if !flags().all(|v| v.count_ones() == 1) || !flags().any(|v| v >= 4) {
        return false;
    }
    let all = flags().fold(0, |all, flag| all | flag);
    number >= 0.0 && number.fract() == 0.0 && (number as i32) & !all == 0
}

/// The values an argument is known to have, each with where it is used when
/// that is not where it is written: the argument itself when it is a string or
/// a number, otherwise those that were assigned to it, such as both strings in
/// `private _mode = if (_x) then { "BLUE" } else { "RED" }`.
fn known(argument: Argument<'_>) -> Vec<(&Expression, Option<Range<usize>>)> {
    let Argument { expression, set } = argument;
    if matches!(expression, Expression::String(..)) || literal_number(expression).is_some() {
        return vec![(expression, None)];
    }
    set.iter()
        .filter_map(|value| match value {
            GameValue::String(Some(value @ Expression::String(..))) => Some(value),
            GameValue::Number(Some(value)) if literal_number(value).is_some() => Some(value),
            _ => None,
        })
        .map(|value| (value, Some(expression.full_span())))
        .collect()
}

/// A number written in the code, which can be negative
#[must_use]
pub fn literal_number(expression: &Expression) -> Option<f32> {
    match expression {
        Expression::Number(number, _) => Some(number.0),
        Expression::UnaryCommand(UnaryCommand::Minus, inner, _) => {
            literal_number(inner).map(|number| -number)
        }
        Expression::UnaryCommand(UnaryCommand::Plus, inner, _) => literal_number(inner),
        _ => None,
    }
}

/// The elements of an array written in the code
fn elements(argument: Argument<'_>) -> Vec<(&Expression, IndexSet<GameValue>)> {
    let Expression::Array(expressions, _) = argument.expression else {
        return Vec::new();
    };
    let Some(GameValue::Array(Some(values), _)) = argument.set.first() else {
        return Vec::new();
    };
    expressions
        .iter()
        .zip(values)
        .map(|(expression, values)| {
            (
                expression,
                values.iter().map(|(value, _)| value.clone()).collect(),
            )
        })
        .collect()
}

/// The kind of position, if it is known for everything the value can be
fn position_kind(set: &IndexSet<GameValue>) -> Option<PositionKind> {
    let mut kinds = set.iter().map(|value| match value {
        GameValue::Array(_, Some(typ)) => PositionKind::from_array_type(typ),
        _ => None,
    });
    let first = kinds.next()??;
    kinds.all(|kind| kind == Some(first)).then_some(first)
}
