use std::{ops::Range, sync::Arc};

use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{BinaryCommand, Expression, Statement, analyze::LintData};

crate::analyze::lint!(LintS59ExitWithInCapture);

impl Lint<LintData> for LintS59ExitWithInCapture {
    fn ident(&self) -> &'static str {
        "exitwith_in_capture"
    }
    fn sort(&self) -> u32 {
        590
    }
    fn description(&self) -> &'static str {
        "Checks for `exitWith` inside `apply`, `select`, `findIf`, `count` or `getOrDefaultCall` captures"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
[4, -1, 9] apply { if (_x %2 < 0) exitWith { 0 }; sqrt _x };
// just 0
_map getOrDefaultCall ["key", { if (_value < 0) exitWith { 0 }; sqrt _value }];
```

**Correct**
```sqf
[4, -1, 9] apply { if (_x %2 < 0) then { continueWith 0 }; sqrt _x };
// [2,0,3]
_map getOrDefaultCall ["key", { if (_value < 0) then { 0 } else { sqrt _value } }];
```
"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::warning() // possible legit use but very unlikely and lint can be disabled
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
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Self::Target,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Expression::BinaryCommand(BinaryCommand::Named(command), lhs, rhs, _) = target else {
            return Vec::new();
        };
        let body = if command.eq_ignore_ascii_case("count") {
            lhs.as_ref()
        } else if command.eq_ignore_ascii_case("apply")
            || command.eq_ignore_ascii_case("select")
            || command.eq_ignore_ascii_case("findIf")
        {
            rhs.as_ref()
        } else if command.eq_ignore_ascii_case("getOrDefaultCall")
            && let Expression::Array(arguments, _) = rhs.as_ref()
            && let Some(code) = arguments.get(1)
        {
            code
        } else {
            return Vec::new();
        };
        let Expression::Code(body) = body else {
            return Vec::new();
        };
        let mut codes: Codes = Vec::new();
        for statement in body.content() {
            match statement {
                Statement::Expression(exp, _)
                | Statement::AssignLocal(_, exp, _)
                | Statement::AssignGlobal(_, exp, _) => {
                    let Expression::BinaryCommand(named, _, _, _) = exp else {
                        continue;
                    };
                    if named.as_str().eq_ignore_ascii_case("exitWith") {
                        codes.push(Arc::new(CodeS59ExitWithInCapture::new(
                            exp.span(),
                            command.clone(),
                            processed,
                            config.severity(),
                        )));
                    }
                }
            }
        }
        codes
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS59ExitWithInCapture {
    span: Range<usize>,
    cmd: String,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS59ExitWithInCapture {
    fn ident(&self) -> &'static str {
        "L-S59"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#exitwith_in_capture")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!("avoid using `exitWith` inside `{}` captures", self.cmd)
    }
    fn label_message(&self) -> String {
        if self.cmd.eq_ignore_ascii_case("getOrDefaultCall") {
            // not a loop, so there is nothing to continue
            "use `then` and `else` instead, or wrap the code in `call`".to_string()
        } else {
            "use `continueWith` instead".to_string()
        }
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS59ExitWithInCapture {
    #[must_use]
    pub fn new(span: Range<usize>, cmd: String, processed: &Processed, severity: Severity) -> Self {
        Self {
            span,
            cmd,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeS59ExitWithInCapture);
