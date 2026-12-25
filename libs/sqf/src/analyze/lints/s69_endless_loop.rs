use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, BinaryCommand, Expression, Statement, UnaryCommand};

crate::analyze::lint!(LintS69EndlessLoop);

impl Lint<LintData> for LintS69EndlessLoop {
    fn ident(&self) -> &'static str {
        "endless_loop"
    }
    fn sort(&self) -> u32 {
        690
    }
    fn description(&self) -> &'static str {
        "Checks for `while {true}` loops that never wait or stop"
    }
    fn documentation(&self) -> &'static str {
        r"### Example

**Incorrect**
```sqf
while {true} do {
    player setDamage 0;
};
```

**Correct**
```sqf
while {true} do {
    player setDamage 0;
    sleep 1;
};
```

### Explanation

A loop without a `sleep` runs as often as it can, which takes time from all other scheduled scripts. In unscheduled code it is stopped after 10,000 iterations.

Loops that use `sleep`, `uiSleep`, `waitUntil`, `exitWith`, `throw`, `break`, `breakWith`, `breakOut` or `breakTo` are not reported, and neither are loops that use `call` on a function, as it can contain any of these. Code that is left out by an `#ifdef` counts too.
"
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
        let Expression::BinaryCommand(BinaryCommand::Named(command), lhs, rhs, _) = target else {
            return Vec::new();
        };
        let Expression::UnaryCommand(UnaryCommand::Named(while_command), condition, span) = &**lhs
        else {
            return Vec::new();
        };
        if !command.eq_ignore_ascii_case("do")
            || !while_command.eq_ignore_ascii_case("while")
            || !is_always_true(condition)
            || uses(rhs, &WAITS_OR_STOPS)
            || calls_function(rhs)
        {
            return Vec::new();
        }
        let Expression::Code(body) = &**rhs else {
            return Vec::new();
        };
        // with other macros it could wait
        let body = body.block_span(processed);
        if processed.left_out_has(body.clone(), &WAITS_OR_STOPS)
            || processed.left_out_has(body, &["call"])
        {
            return Vec::new();
        }
        vec![Arc::new(CodeS69EndlessLoop::new(
            span.start..condition.full_span().end,
            processed,
            config.severity(),
        ))]
    }
}

const WAITS_OR_STOPS: [&str; 9] = [
    "sleep",
    "uiSleep",
    "waitUntil",
    "exitWith",
    "throw",
    "break",
    "breakWith",
    "breakOut",
    "breakTo",
];

fn is_always_true(condition: &Expression) -> bool {
    let Expression::Code(code) = condition else {
        return false;
    };
    matches!(
        code.content(),
        [Statement::Expression(Expression::Boolean(true, _), _)]
    )
}

/// `call` can do anything, unless it is used on code that is right there
fn calls_function(expression: &Expression) -> bool {
    expression
        .walk_expressions()
        .iter()
        .any(|expression| match expression {
            Expression::UnaryCommand(UnaryCommand::Named(command), code, _)
            | Expression::BinaryCommand(BinaryCommand::Named(command), _, code, _) => {
                command.eq_ignore_ascii_case("call") && !code.is_code()
            }
            _ => false,
        })
}

/// Is a command used anywhere in the expression, including in nested code
fn uses(expression: &Expression, names: &[&str]) -> bool {
    expression.walk_expressions().iter().any(|expression| {
        expression
            .command_name()
            .is_some_and(|command| names.iter().any(|name| name.eq_ignore_ascii_case(command)))
    })
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS69EndlessLoop {
    span: Range<usize>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS69EndlessLoop {
    fn ident(&self) -> &'static str {
        "L-S69"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#endless_loop")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        "loop never waits or stops".to_string()
    }
    fn label_message(&self) -> String {
        "runs as often as possible".to_string()
    }
    fn help(&self) -> Option<String> {
        Some("add a `sleep`, or a condition".to_string())
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS69EndlessLoop {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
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
