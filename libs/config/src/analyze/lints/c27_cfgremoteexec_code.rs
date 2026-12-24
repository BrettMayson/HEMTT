use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, Class, Config, Property};

crate::analyze::lint!(LintC27CfgRemoteExecCode);

impl Lint<LintData> for LintC27CfgRemoteExecCode {
    fn ident(&self) -> &'static str {
        "cfgremoteexec_code"
    }

    fn sort(&self) -> u32 {
        270
    }

    fn description(&self) -> &'static str {
        "Reports on CfgRemoteExec allowing clients to execute any code"
    }

    fn documentation(&self) -> &'static str {
        r"### Example

**Incorrect**
```hpp
class CfgRemoteExec {
    class Commands {
        mode = 1;
        class call { allowedTargets = 0; };
    };
};
```

**Correct**
```hpp
class CfgRemoteExec {
    class Functions {
        mode = 1;
        class abe_fnc_openDoor { allowedTargets = 2; };
    };
    class Commands {
        mode = 1;
    };
};
```

### Explanation

Allowing `call`, `spawn`, `execVM`, `BIS_fnc_call` and similar makes the rest of `CfgRemoteExec` useless. Any client can use them to run any code on every other machine, including the server.

Add a function for what is needed, and allow that instead.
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
    type Target = Config;
    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Config,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let mut codes: Codes = Vec::new();
        for root in classes(&target.0, &["CfgRemoteExec"]) {
            for list in classes(root.properties(), &["Functions", "Commands"]) {
                for class in classes(list.properties(), &RUNS_CODE) {
                    let Some(name) = class.name() else {
                        continue;
                    };
                    codes.push(Arc::new(CodeC27CfgRemoteExecCode::new(
                        name.span().clone(),
                        name.as_str().to_string(),
                        processed,
                        config.severity(),
                    )));
                }
            }
        }
        codes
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

fn classes<'a>(properties: &'a [Property], names: &[&str]) -> impl Iterator<Item = &'a Class> {
    properties.iter().filter_map(move |property| match property {
        Property::Class(class @ Class::Local { name, .. })
            if names
                .iter()
                .any(|wanted| name.as_str().eq_ignore_ascii_case(wanted)) =>
        {
            Some(class)
        }
        _ => None,
    })
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeC27CfgRemoteExecCode {
    span: Range<usize>,
    name: String,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeC27CfgRemoteExecCode {
    fn ident(&self) -> &'static str {
        "L-C27"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/config.html#cfgremoteexec_code")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        format!("allowing `{}` lets clients execute any code", self.name)
    }

    fn label_message(&self) -> String {
        "executes any code".to_string()
    }

    fn help(&self) -> Option<String> {
        Some("allow a function that only does what is needed".to_string())
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeC27CfgRemoteExecCode {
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
