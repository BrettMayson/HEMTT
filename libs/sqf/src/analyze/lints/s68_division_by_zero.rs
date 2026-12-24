use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, BinaryCommand, Expression, UnaryCommand};

crate::analyze::lint!(LintS68DivisionByZero);

impl Lint<LintData> for LintS68DivisionByZero {
    fn ident(&self) -> &'static str {
        "division_by_zero"
    }
    fn sort(&self) -> u32 {
        680
    }
    fn description(&self) -> &'static str {
        "Checks for dividing by zero"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
private _ratio = _hits / 0;
```

### Explanation

Dividing by zero causes a "Zero divisor" error in the game. This also reports a macro that is zero.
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
        let Expression::BinaryCommand(BinaryCommand::Div, _, rhs, _) = target else {
            return Vec::new();
        };
        if !is_zero(rhs) {
            return Vec::new();
        }
        vec![Arc::new(CodeS68DivisionByZero::new(
            rhs.full_span(),
            processed,
            config.severity(),
        ))]
    }
}

fn is_zero(expression: &Expression) -> bool {
    match expression {
        Expression::Number(number, _) => number.0 == 0.0,
        Expression::UnaryCommand(UnaryCommand::Plus | UnaryCommand::Minus, value, _) => {
            is_zero(value)
        }
        _ => false,
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS68DivisionByZero {
    span: Range<usize>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS68DivisionByZero {
    fn ident(&self) -> &'static str {
        "L-S68"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#division_by_zero")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        "division by zero".to_string()
    }
    fn label_message(&self) -> String {
        "is always zero".to_string()
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS68DivisionByZero {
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
