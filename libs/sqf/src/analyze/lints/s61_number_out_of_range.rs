use std::sync::Arc;

use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{
    Statements,
    analyze::{
        LintData,
        inspector::{
            Issue,
            values::{AllowedValues, UnexpectedValue, literal_number},
        },
    },
};

crate::analyze::lint!(LintS61NumberOutOfRange);

impl Lint<LintData> for LintS61NumberOutOfRange {
    fn ident(&self) -> &'static str {
        "number_out_of_range"
    }
    fn sort(&self) -> u32 {
        610
    }
    fn description(&self) -> &'static str {
        "Checks for numbers outside of the range a command accepts"
    }
    fn documentation(&self) -> &'static str {
        r"### Example

**Incorrect**
```sqf
_vehicle setFuel 50; // a full tank is 1
```

**Correct**
```sqf
_vehicle setFuel 0.5;
```

### Explanation

The game usually uses the closest number it accepts, which hides mistakes such as using a percentage.

Only numbers written directly in the arguments are checked.
"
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
    type Target = Statements;
    fn run(
        &self,
        _project: Option<&hemtt_common::config::ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Statements,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        target
            .issues()
            .iter()
            .filter_map(|issue| {
                let Issue::UnexpectedValue(value) = issue else {
                    return None;
                };
                let AllowedValues::Range(min, max) = value.allowed else {
                    return None; // L-S60
                };
                Some(Arc::new(CodeS61NumberOutOfRange::new(
                    value.clone(),
                    (min, max),
                    processed,
                    config.severity(),
                )) as Arc<dyn Code>)
            })
            .collect()
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS61NumberOutOfRange {
    value: UnexpectedValue,
    range: (i32, i32),
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS61NumberOutOfRange {
    fn ident(&self) -> &'static str {
        "L-S61"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#number_out_of_range")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        let (min, max) = self.range;
        format!(
            "`{}` expects a number from {min} to {max}",
            self.value.command
        )
    }
    fn label_message(&self) -> String {
        let (min, _) = self.range;
        if literal_number(&self.value.value)
            .is_some_and(|number| f64::from(number) < f64::from(min))
        {
            "too low".to_string()
        } else {
            "too high".to_string()
        }
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS61NumberOutOfRange {
    #[must_use]
    pub fn new(
        value: UnexpectedValue,
        range: (i32, i32),
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        let mut code = Self {
            value,
            range,
            severity,
            diagnostic: None,
        };
        code.diagnostic =
            Diagnostic::from_code_processed(&code, code.value.value.full_span(), processed).map(
                |diagnostic| super::s60_unknown_value::with_use(diagnostic, &code.value, processed),
            );
        code
    }
}
