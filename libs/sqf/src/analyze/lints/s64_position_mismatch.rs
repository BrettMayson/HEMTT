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
        inspector::{Issue, values::PositionMismatch},
    },
};

crate::analyze::lint!(LintS64PositionMismatch);

impl Lint<LintData> for LintS64PositionMismatch {
    fn ident(&self) -> &'static str {
        "position_mismatch"
    }
    fn sort(&self) -> u32 {
        640
    }
    fn description(&self) -> &'static str {
        "Checks for positions used with a command that expects another kind of position"
    }
    fn documentation(&self) -> &'static str {
        r"### Example

**Incorrect**
```sqf
_crate setPosATL (getPosASL player); // high in the air, unless the ground is at sea level
```

**Correct**
```sqf
_crate setPosASL (getPosASL player);
_crate setPosATL (ASLToATL getPosASL player);
```

### Explanation

Every kind of [position](https://community.bistudio.com/wiki/Position) is an array of three numbers, so the game can't tell them apart. The height is relative to the ground for some, and to the sea level for others.

`PositionAGL` and `PositionATL` are the same over land, and can be used for each other. So can `PositionASL`, `PositionASLW` and `PositionWorld`.

Positions whose height is changed with `set` are not checked. Nor are the results of `vectorAdd` and other commands that return any kind of position.
"
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::help() // works by accident near the sea level or the ground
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
                let Issue::PositionMismatch(mismatch) = issue else {
                    return None;
                };
                Some(Arc::new(CodeS64PositionMismatch::new(
                    mismatch.clone(),
                    processed,
                    config.severity(),
                )) as Arc<dyn Code>)
            })
            .collect()
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS64PositionMismatch {
    mismatch: PositionMismatch,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS64PositionMismatch {
    fn ident(&self) -> &'static str {
        "L-S64"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#position_mismatch")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!(
            "`{}` expects {}, not {}",
            self.mismatch.command, self.mismatch.expected, self.mismatch.found
        )
    }
    fn label_message(&self) -> String {
        format!("this is {}", self.mismatch.found)
    }
    fn note(&self) -> Option<String> {
        let PositionMismatch {
            expected, found, ..
        } = &self.mismatch;
        Some(format!(
            "{found}: {}\n{expected}: {}",
            found.description(),
            expected.description()
        ))
    }
    fn help(&self) -> Option<String> {
        self.mismatch
            .found
            .conversion_to(self.mismatch.expected)
            .map(|command| format!("convert it with `{command}`"))
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS64PositionMismatch {
    #[must_use]
    pub fn new(mismatch: PositionMismatch, processed: &Processed, severity: Severity) -> Self {
        let mut code = Self {
            mismatch,
            severity,
            diagnostic: None,
        };
        code.diagnostic =
            Diagnostic::from_code_processed(&code, code.mismatch.span.clone(), processed);
        code
    }
}
