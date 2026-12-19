use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, BinaryCommand, Expression, UnaryCommand};

crate::analyze::lint!(LintS67SelfComparison);

impl Lint<LintData> for LintS67SelfComparison {
    fn ident(&self) -> &'static str {
        "self_comparison"
    }
    fn sort(&self) -> u32 {
        670
    }
    fn description(&self) -> &'static str {
        "Checks for comparing a value with itself"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
if (_unit == _unit) then { hint "same" };
if (_distance > _distance) then { hint "further" };
if (alive _unit && alive _unit) then { hint "alive" };
```

**Correct**
```sqf
if (_unit == player) then { hint "same" };
if (_distance > _maxDistance) then { hint "further" };
if (alive _unit && alive _target) then { hint "alive" };
```

### Explanation

Both sides are always the same, which is usually a typo.

Commands that can return something else each time, such as `random`, are not reported, and neither are values that come from a macro.
"#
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
    type Target = Expression;
    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Expression,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Expression::BinaryCommand(operator, lhs, rhs, _) = target else {
            return Vec::new();
        };
        let outcome = match operator {
            BinaryCommand::Eq | BinaryCommand::GreaterEq | BinaryCommand::LessEq => Some(true),
            BinaryCommand::NotEq | BinaryCommand::Greater | BinaryCommand::Less => Some(false),
            BinaryCommand::And | BinaryCommand::Or => None,
            BinaryCommand::Named(name) if name.eq_ignore_ascii_case("isEqualTo") => Some(true),
            BinaryCommand::Named(name) if name.eq_ignore_ascii_case("isNotEqualTo") => Some(false),
            _ => return Vec::new(),
        };
        if !has_variable(lhs) || !same(lhs, rhs) {
            return Vec::new();
        }
        let span = target.full_span();
        let from_macro = |position: usize| {
            processed
                .mapping(position)
                .is_none_or(hemtt_workspace::reporting::Mapping::was_macro)
        };
        if from_macro(lhs.full_span().start) || from_macro(rhs.full_span().start) {
            return Vec::new();
        }
        vec![Arc::new(CodeS67SelfComparison::new(
            span,
            outcome,
            processed,
            config.severity(),
        ))]
    }
}

/// Commands without side effects that return the same when used twice
const STABLE_UNARY: [&str; 28] = [
    "abs", "alive", "assignedvehicle", "behaviour", "captive", "count", "damage", "driver",
    "face", "faction", "getdir", "getpos", "getposasl", "getposatl", "group", "gunner", "isnil",
    "isnull", "isplayer", "leader", "lifestate", "name", "side", "stance", "str", "typeof",
    "vehicle", "vehiclevarname",
];

const STABLE_BINARY: [&str; 4] = ["distance", "distance2d", "getvariable", "select"];

fn has_variable(expression: &Expression) -> bool {
    expression
        .walk_expressions()
        .iter()
        .any(|expression| matches!(expression, Expression::Variable(..)))
}

/// Do both always have the same value?
fn same(lhs: &Expression, rhs: &Expression) -> bool {
    match (lhs, rhs) {
        (Expression::Variable(lhs, _), Expression::Variable(rhs, _)) => {
            lhs.eq_ignore_ascii_case(rhs)
        }
        (Expression::String(lhs, _, _), Expression::String(rhs, _, _)) => lhs == rhs,
        (Expression::Number(lhs, _), Expression::Number(rhs, _)) => lhs == rhs,
        (Expression::Boolean(lhs, _), Expression::Boolean(rhs, _)) => lhs == rhs,
        (Expression::Array(lhs, _), Expression::Array(rhs, _)) => {
            lhs.len() == rhs.len() && lhs.iter().zip(rhs).all(|(lhs, rhs)| same(lhs, rhs))
        }
        (
            Expression::UnaryCommand(lhs_command, lhs, _),
            Expression::UnaryCommand(rhs_command, rhs, _),
        ) => {
            let stable = match (lhs_command, rhs_command) {
                (UnaryCommand::Named(lhs), UnaryCommand::Named(rhs)) => {
                    lhs.eq_ignore_ascii_case(rhs)
                        && STABLE_UNARY.contains(&lhs.to_ascii_lowercase().as_str())
                }
                (lhs, rhs) => lhs == rhs,
            };
            stable && same(lhs, rhs)
        }
        (
            Expression::BinaryCommand(lhs_command, lhs_left, lhs_right, _),
            Expression::BinaryCommand(rhs_command, rhs_left, rhs_right, _),
        ) => {
            let stable = match (lhs_command, rhs_command) {
                (BinaryCommand::Named(lhs), BinaryCommand::Named(rhs)) => {
                    lhs.eq_ignore_ascii_case(rhs)
                        && STABLE_BINARY.contains(&lhs.to_ascii_lowercase().as_str())
                }
                (lhs, rhs) => lhs == rhs,
            };
            stable && same(lhs_left, rhs_left) && same(lhs_right, rhs_right)
        }
        _ => false,
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS67SelfComparison {
    span: Range<usize>,
    outcome: Option<bool>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS67SelfComparison {
    fn ident(&self) -> &'static str {
        "L-S67"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#self_comparison")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        "both sides are the same".to_string()
    }
    fn label_message(&self) -> String {
        self.outcome.map_or_else(
            || "has no effect".to_string(),
            |outcome| format!("always {outcome}"),
        )
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS67SelfComparison {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        outcome: Option<bool>,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            outcome,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
    fn generate_processed(mut self, processed: &Processed) -> Self {
        self.diagnostic = Diagnostic::from_code_processed(&self, self.span.clone(), processed);
        self
    }
}
