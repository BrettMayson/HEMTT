use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments, LintEnabled};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, Expression, UnaryCommand};

crate::analyze::lint!(LintS70WaitUntil);

impl Lint<LintData> for LintS70WaitUntil {
    fn ident(&self) -> &'static str {
        "wait_until"
    }
    fn sort(&self) -> u32 {
        700
    }
    fn description(&self) -> &'static str {
        "Checks for `waitUntil` that checks its condition on every frame"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
waitUntil { !alive _unit };
```

**Correct**
```sqf
waitUntil { sleep 1; !alive _unit };
// or with CBA, which doesn't need scheduled code
[{ !alive _this }, { hint "dead" }, _unit] call CBA_fnc_waitUntilAndExecute;
```

### Explanation

Without a `sleep`, the condition of `waitUntil` is checked up to once every frame. It also takes time from all other scheduled scripts, and with many of them running it can be a long time before the condition is checked again.

An event handler is better than both, when there is one for what the code is waiting for.
"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::help().with_enabled(LintEnabled::Pedantic)
    }
    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

const SLEEPS: [&str; 2] = ["sleep", "uiSleep"];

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
        let Expression::UnaryCommand(UnaryCommand::Named(command), condition, span) = target else {
            return Vec::new();
        };
        if !command.eq_ignore_ascii_case("waitUntil")
            || uses(condition, &SLEEPS)
        {
            return Vec::new();
        }
        let Expression::Code(code) = &**condition else {
            return Vec::new();
        };
        // with other macros it does sleep
        if processed.left_out_has(code.block_span(processed), &SLEEPS) {
            return Vec::new();
        }
        vec![Arc::new(CodeS70WaitUntil::new(
            span.clone(),
            processed,
            config.severity(),
        ))]
    }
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
pub struct CodeS70WaitUntil {
    span: Range<usize>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS70WaitUntil {
    fn ident(&self) -> &'static str {
        "L-S70"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#wait_until")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        "`waitUntil` without a `sleep`".to_string()
    }
    fn label_message(&self) -> String {
        "checked on every frame".to_string()
    }
    fn help(&self) -> Option<String> {
        Some("add a `sleep` to the condition, or use an event handler or `CBA_fnc_waitUntilAndExecute`".to_string())
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS70WaitUntil {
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
