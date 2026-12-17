use std::{ops::Range, sync::Arc};

use arma3_wiki::model::{Call, Value};
use hemtt_common::{closest_value, config::LintConfig};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{
    BinaryCommand, Expression, Statement, UnaryCommand,
    analyze::{LintData, inspector::values::literal_number},
    parser::database::Database,
};

crate::analyze::lint!(LintS62ImpossibleComparison);

impl Lint<LintData> for LintS62ImpossibleComparison {
    fn ident(&self) -> &'static str {
        "impossible_comparison"
    }
    fn sort(&self) -> u32 {
        620
    }
    fn description(&self) -> &'static str {
        "Checks for comparisons with a value that a command never returns"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
if (stance player == "STANDING") then { hint "up" }; // it is "STAND"
if (stance player isEqualTo "stand") then { hint "up" }; // isEqualTo is case-sensitive
switch (stance player) do {
    case "Prone": { hint "down" }; // so is switch
};
```

**Correct**
```sqf
if (stance player == "STAND") then { hint "up" };
if (stance player isEqualTo "STAND") then { hint "up" };
switch (stance player) do {
    case "PRONE": { hint "down" };
};
```

### Explanation

Some commands only return certain values. Comparing the result with anything else always has the same outcome.

`==` and `!=` ignore the case of strings. `isEqualTo`, `isNotEqualTo`, `in` and `switch` do not.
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
        _project: Option<&hemtt_common::config::ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Expression,
        data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        comparisons(target)
            .into_iter()
            .filter_map(|comparison| {
                let returned = ReturnedValues::of(comparison.command, &data.database)?;
                let problem = returned.check(&comparison)?;
                Some(Arc::new(CodeS62ImpossibleComparison::new(
                    comparison.command.command_name()?.to_string(),
                    comparison.value,
                    comparison.kind,
                    problem,
                    processed,
                    config.severity(),
                )) as Arc<dyn Code>)
            })
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Equal,
    NotEqual,
    /// One of the values in an array
    In,
    Case,
}

struct Comparison<'a> {
    command: &'a Expression,
    value: &'a Expression,
    kind: Kind,
    /// The command used to compare, if it is case-sensitive
    case_sensitive: Option<&'static str>,
}

/// Every comparison of a command with a value made by an expression
fn comparisons(expression: &Expression) -> Vec<Comparison<'_>> {
    let Expression::BinaryCommand(operator, lhs, rhs, _) = expression else {
        return Vec::new();
    };
    let (kind, case_sensitive) = match operator {
        BinaryCommand::Eq => (Kind::Equal, None),
        BinaryCommand::NotEq => (Kind::NotEqual, None),
        BinaryCommand::Named(name) => match name.to_ascii_lowercase().as_str() {
            "isequalto" => (Kind::Equal, Some("isEqualTo")),
            "isnotequalto" => (Kind::NotEqual, Some("isNotEqualTo")),
            "in" => {
                let Expression::Array(values, _) = &**rhs else {
                    return Vec::new();
                };
                return values
                    .iter()
                    .map(|value| Comparison {
                        command: lhs,
                        value,
                        kind: Kind::In,
                        case_sensitive: Some("in"),
                    })
                    .collect();
            }
            "do" => return cases(lhs, rhs),
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let (command, value) = if lhs.command_name().is_some() && literal_number(lhs).is_none() {
        (lhs, rhs)
    } else {
        (rhs, lhs)
    };
    vec![Comparison {
        command,
        value,
        kind,
        case_sensitive,
    }]
}

/// The comparisons made by `switch (command) do { case value: {} }`
fn cases<'a>(switch: &'a Expression, body: &'a Expression) -> Vec<Comparison<'a>> {
    let Expression::UnaryCommand(UnaryCommand::Named(name), command, _) = switch else {
        return Vec::new();
    };
    let Expression::Code(body) = body else {
        return Vec::new();
    };
    if !name.eq_ignore_ascii_case("switch") {
        return Vec::new();
    }
    body.content()
        .iter()
        .filter_map(|statement| {
            let Statement::Expression(expression, _) = statement else {
                return None;
            };
            let case = match expression {
                Expression::BinaryCommand(BinaryCommand::Associate, case, _, _) => case,
                case => case, // falls through to the next one
            };
            let Expression::UnaryCommand(UnaryCommand::Named(name), value, _) = case else {
                return None;
            };
            name.eq_ignore_ascii_case("case").then_some(Comparison {
                command,
                value,
                kind: Kind::Case,
                case_sensitive: Some("switch"),
            })
        })
        .collect()
}

/// Every value a command can return
#[derive(Default)]
struct ReturnedValues {
    strings: Vec<String>,
    numbers: Vec<i32>,
    /// A string that is not described can be returned
    any_string: bool,
    any_number: bool,
}

enum Problem {
    /// Never returned, with the values that are
    Never(Vec<String>),
    /// Returned with another case, which matters to the command
    Case(String, &'static str),
}

impl ReturnedValues {
    fn of(command: &Expression, database: &Database) -> Option<Self> {
        let mut returned = Self::default();
        let syntaxes = database
            .wiki()
            .commands()
            .get(command.command_name()?)?
            .syntax();
        for syntax in syntaxes {
            if matches!(
                (syntax.call(), command),
                (Call::Nular, Expression::NularCommand(..))
                    | (Call::Unary(_), Expression::UnaryCommand(..))
                    | (Call::Binary(..), Expression::BinaryCommand(..))
            ) {
                returned.add(syntax.ret().typ());
            }
        }
        (!returned.strings.is_empty() || !returned.numbers.is_empty()).then_some(returned)
    }

    fn add(&mut self, value: &Value) {
        match value {
            Value::StringEnum(values) => self
                .strings
                .extend(values.iter().map(|value| value.value.clone())),
            Value::NumberEnum(values) => {
                self.numbers.extend(values.iter().map(|value| value.value));
            }
            Value::OneOf(types) => types.iter().for_each(|one| self.add(&one.typ)),
            Value::String => self.any_string = true,
            Value::Number | Value::NumberRange(..) | Value::EdenID => self.any_number = true,
            Value::Anything | Value::Unknown(_) => {
                self.any_string = true;
                self.any_number = true;
            }
            _ => {}
        }
    }

    fn check(&self, comparison: &Comparison) -> Option<Problem> {
        if let Some(number) = literal_number(comparison.value) {
            let is_returned = self.any_number
                || self.numbers.is_empty()
                || self
                    .numbers
                    .iter()
                    .any(|value| (f64::from(*value) - f64::from(number)).abs() < f64::EPSILON);
            return (!is_returned)
                .then(|| Problem::Never(self.numbers.iter().map(ToString::to_string).collect()));
        }
        let Expression::String(text, _, _) = comparison.value else {
            return None;
        };
        // an empty string is what most commands return for `objNull` and such
        if self.any_string || self.strings.is_empty() || text.is_empty() {
            return None;
        }
        if self.strings.iter().any(|value| **value == **text) {
            return None;
        }
        let returned = self
            .strings
            .iter()
            .find(|value| value.eq_ignore_ascii_case(text));
        match (returned, comparison.case_sensitive) {
            (Some(value), Some(operator)) => Some(Problem::Case(value.clone(), operator)),
            (Some(_), None) => None,
            (None, _) => Some(Problem::Never(
                self.strings
                    .iter()
                    .map(|value| format!("\"{value}\""))
                    .collect(),
            )),
        }
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS62ImpossibleComparison {
    command: String,
    value: Expression,
    kind: Kind,
    problem: Problem,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS62ImpossibleComparison {
    fn ident(&self) -> &'static str {
        "L-S62"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#impossible_comparison")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!(
            "`{}` never returns {}",
            self.command,
            self.value.source(false)
        )
    }
    fn label_message(&self) -> String {
        match self.kind {
            Kind::Equal => "this is always false",
            Kind::NotEqual => "this is always true",
            Kind::In => "this never matches",
            Kind::Case => "this case is never used",
        }
        .to_string()
    }
    fn note(&self) -> Option<String> {
        Some(match &self.problem {
            Problem::Never(values) => format!("it returns one of: {}", values.join(", ")),
            Problem::Case(value, operator) => {
                format!("it returns \"{value}\", and `{operator}` is case-sensitive")
            }
        })
    }
    fn suggestion(&self) -> Option<String> {
        let Expression::String(text, _, wrapper) = &self.value else {
            return None;
        };
        let value = match &self.problem {
            Problem::Case(value, _) => value.as_str(),
            Problem::Never(values) => {
                let values = values
                    .iter()
                    .map(|value| value.trim_matches('"'))
                    .collect::<Vec<_>>();
                closest_value(text, &values)?
            }
        };
        let wrapper = wrapper.as_str();
        Some(format!("{wrapper}{value}{wrapper}"))
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS62ImpossibleComparison {
    fn new(
        command: String,
        value: &Expression,
        kind: Kind,
        problem: Problem,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        let span: Range<usize> = value.full_span();
        let mut code = Self {
            command,
            value: value.clone(),
            kind,
            problem,
            severity,
            diagnostic: None,
        };
        code.diagnostic = Diagnostic::from_code_processed(&code, span, processed);
        code
    }
}
