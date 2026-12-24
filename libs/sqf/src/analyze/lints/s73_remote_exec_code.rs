use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments, LintEnabled};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, BinaryCommand, Expression};

crate::analyze::lint!(LintS73RemoteExecCode);

impl Lint<LintData> for LintS73RemoteExecCode {
    fn ident(&self) -> &'static str {
        "remote_exec_code"
    }
    fn sort(&self) -> u32 {
        730
    }
    fn description(&self) -> &'static str {
        "Checks for remotely executing any code"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
[[], { player setDamage 0 }] remoteExec ["call", -2];
```

**Correct**
```sqf
[] remoteExec ["abe_fnc_heal", -2];
```

### Explanation

For this to work, `CfgRemoteExec` has to allow `call`, `spawn` or `execVM` for clients. Any client can then run any code on every other machine, including the server.

Use a function instead, and only allow that function in `CfgRemoteExec`.
"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::warning().with_enabled(LintEnabled::Pedantic)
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
        let Expression::BinaryCommand(BinaryCommand::Named(command), _, rhs, _) = target else {
            return Vec::new();
        };
        if !command.eq_ignore_ascii_case("remoteExec")
            && !command.eq_ignore_ascii_case("remoteExecCall")
        {
            return Vec::new();
        }

        let name = match &**rhs {
            Expression::Array(items, _) => items.first(),
            other => Some(other),
        };
        let Some(Expression::String(name, span, _)) = name else {
            return Vec::new();
        };
        if !RUNS_CODE.iter().any(|code| code.eq_ignore_ascii_case(name)) {
            return Vec::new();
        }
        vec![Arc::new(CodeS73RemoteExecCode::new(
            span.clone(),
            name.to_string(),
            processed,
            config.severity(),
        ))]
    }
}

const RUNS_CODE: [&str; 8] = [
    "call",
    "spawn",
    "execVM",
    "exec",
    "execFSM",
    "BIS_fnc_call",
    "BIS_fnc_spawn",
    "BIS_fnc_execVM",
];

#[allow(clippy::module_name_repetitions)]
pub struct CodeS73RemoteExecCode {
    span: Range<usize>,
    name: String,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS73RemoteExecCode {
    fn ident(&self) -> &'static str {
        "L-S73"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#remote_exec_code")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!("remotely executing any code with `{}`", self.name)
    }
    fn label_message(&self) -> String {
        "executes any code".to_string()
    }
    fn help(&self) -> Option<String> {
        Some("use a function, and allow it in `CfgRemoteExec`".to_string())
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS73RemoteExecCode {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        name: String,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            name,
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
