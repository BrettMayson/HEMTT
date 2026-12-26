use std::{ops::Range, sync::Arc};

use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{BinaryCommand, Expression, Statement, Statements, UnaryCommand, analyze::LintData};

crate::analyze::lint!(LintS42ForRange);

impl Lint<LintData> for LintS42ForRange {
    fn ident(&self) -> &'static str {
        "for_range"
    }

    fn sort(&self) -> u32 {
        420
    }

    fn description(&self) -> &'static str {
        "Checks for `for [{},{},{}]` loops, where `for .. from .. to .. do` could be used instead"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
for [{_i = 0}, {_i < 10}, {_i = _i + 1}] do {
    // code
};
```
**Correct**
```sqf
for "_i" from 0 to 9 do {
    // code
};
```

### Explanation

For loops using `for [{},{},{}]` are less efficient than using `for .. from .. to .. do`. The latter is more readable and performs better, as it avoids the overhead of evaluating the loop condition and increment expressions on each iteration.

`to` is inclusive, so a loop that used `<` or `>` needs to end one step earlier.
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::help()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

struct Runner;
impl LintRunner<LintData> for Runner {
    type Target = crate::Expression;

    fn run(
        &self,
        _project: Option<&hemtt_common::config::ProjectConfig>,
        config: &LintConfig,
        processed: Option<&hemtt_workspace::reporting::Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Self::Target,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Expression::BinaryCommand(BinaryCommand::Named(cmd), lhs, _, _) = target else {
            return Vec::new();
        };

        if !cmd.eq_ignore_ascii_case("do") {
            return Vec::new();
        }

        let Expression::UnaryCommand(UnaryCommand::Named(unary_cmd), lhs, for_span) = lhs.as_ref()
        else {
            return Vec::new();
        };
        if !unary_cmd.eq_ignore_ascii_case("for") {
            return Vec::new();
        }
        let span_start = for_span.start;

        let Expression::Array(parts, _) = lhs.as_ref() else {
            return Vec::new();
        };

        // First part is AssignGlobal
        let Some(Expression::Code(Statements {
            content: statements,
            ..
        })) = parts.first()
        else {
            return Vec::new();
        };
        if statements.len() != 1 {
            return Vec::new();
        }
        let Some(Statement::AssignGlobal(variable, Expression::Number(from, _), _)) =
            statements.first()
        else {
            return Vec::new();
        };

        // Second part is a comparison
        let Some(Expression::Code(Statements {
            content: statements,
            ..
        })) = parts.get(1)
        else {
            return Vec::new();
        };
        let [Statement::Expression(Expression::BinaryCommand(comparison, compared, limit, _), _)] =
            statements.as_slice()
        else {
            return Vec::new();
        };
        let Expression::Number(limit, _) = limit.as_ref() else {
            return Vec::new();
        };

        // Third part is an increment
        let Some(Expression::Code(Statements {
            content: statements,
            ..
        })) = parts.get(2)
        else {
            return Vec::new();
        };
        let [
            Statement::AssignGlobal(
                assigned,
                Expression::BinaryCommand(operation, changed, step, _),
                _,
            ),
        ] = statements.as_slice()
        else {
            return Vec::new();
        };
        let Expression::Number(step, _) = step.as_ref() else {
            return Vec::new();
        };
        let step = match operation {
            BinaryCommand::Add => step.0,
            BinaryCommand::Sub => -step.0,
            _ => return Vec::new(),
        };

        // All three parts need to be about the same variable
        let is_variable = |expression: &Expression| matches!(expression, Expression::Variable(name, _) if name.eq_ignore_ascii_case(variable));
        if !assigned.eq_ignore_ascii_case(variable)
            || !is_variable(compared)
            || !is_variable(changed)
        {
            return Vec::new();
        }

        let Some(to) = last_value(from.0, comparison, limit.0, step) else {
            return Vec::new();
        };

        vec![Arc::new(CodeS42ForRange::new(
            span_start..target.span().end,
            processed,
            config.severity(),
            variable.clone(),
            from.0,
            to,
            step,
        ))]
    }
}

/// The value to use for `to`, which is inclusive
///
/// Returns `None` if the loop never runs or never ends, or if the last value can't be known exactly
fn last_value(from: f32, comparison: &BinaryCommand, limit: f32, step: f32) -> Option<f32> {
    let (ascending, inclusive) = match comparison {
        BinaryCommand::Less => (true, false),
        BinaryCommand::LessEq => (true, true),
        BinaryCommand::Greater => (false, false),
        BinaryCommand::GreaterEq => (false, true),
        _ => return None,
    };
    if step == 0.0 || ascending != (step > 0.0) {
        return None;
    }
    let distance = (limit - from) * step.signum();
    if distance < 0.0 || (distance == 0.0 && !inclusive) {
        return None;
    }
    if inclusive {
        return Some(limit);
    }
    // Adding fractions is not exact, so it isn't certain which value is the last one before the limit
    if [from, limit, step].iter().any(|n| n.fract() != 0.0) {
        return None;
    }
    let steps = (distance / step.abs()).ceil() - 1.0;
    Some(steps.mul_add(step, from))
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS42ForRange {
    span: Range<usize>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
    variable: String,
    from: f32,
    to: f32,
    step: f32,
}

impl Code for CodeS42ForRange {
    fn ident(&self) -> &'static str {
        "L-S42"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#for_range")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        String::from("use `for .. from .. to .. do` instead of `for [{},{},{}]`")
    }

    fn label_message(&self) -> String {
        "use `for .. from .. to .. do`".to_string()
    }

    fn suggestion(&self) -> Option<String> {
        if (self.step - 1.0).abs() < f32::EPSILON {
            Some(format!(
                "for \"{}\" from {} to {} do",
                self.variable, self.from, self.to
            ))
        } else {
            Some(format!(
                "for \"{}\" from {} to {} step {} do",
                self.variable, self.from, self.to, self.step
            ))
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS42ForRange {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        processed: &Processed,
        severity: Severity,
        variable: String,
        from: f32,
        to: f32,
        step: f32,
    ) -> Self {
        Self {
            span,
            severity,
            diagnostic: None,
            variable,
            from,
            to,
            step,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeS42ForRange);
