use std::sync::Arc;

use hemtt_common::config::{LintConfig, LintEnabled, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    WorkspacePath,
    addons::Addon,
    lint::{AnyLintRunner, Lint, LintRunner},
    remote_exec::{Denied, RemoteExecCall, RemoteExecRules},
    reporting::{Code, Codes, Diagnostic, Label, Processed, Severity},
};

use crate::{BinaryCommand, Expression, UnaryCommand, analyze::LintData};

crate::analyze::lint!(LintS72RemoteExecDenied);

impl Lint<LintData> for LintS72RemoteExecDenied {
    fn ident(&self) -> &'static str {
        "remote_exec_denied"
    }
    fn sort(&self) -> u32 {
        720
    }
    fn description(&self) -> &'static str {
        "Checks for `remoteExec` that `CfgRemoteExec` does not allow"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```hpp
class CfgRemoteExec {
    class Functions {
        mode = 1;
        class abe_fnc_openDoor { allowedTargets = 2; };
    };
};
```
```sqf
[_door] remoteExec ["abe_fnc_closeDoor", 2]; // not allowed
[_door] remoteExec ["abe_fnc_openDoor", 0]; // only allowed on the server
```

### Explanation

With `mode = 1`, clients can only remotely execute what is listed in `CfgRemoteExec`. With `mode = 0` they can't execute anything. The game only writes a line in the log of the server when something is denied.

The server can always execute everything, so this can be ignored for code that only runs on the server.

When `CfgRemoteExec` is in a `description.ext`, only the code in that mission is checked. Nothing is checked when the project does not have a `CfgRemoteExec`.
"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::help().with_enabled(LintEnabled::Pedantic)
    }
    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner), Box::new(RunnerFinal)]
    }
}

struct Runner;
impl LintRunner<LintData> for Runner {
    type Target = Expression;
    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        _config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Expression,
        data: &LintData,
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

        let (name, target) = match &**rhs {
            Expression::Array(items, _) => (items.first(), items.get(1)),
            other => (Some(other), None),
        };
        let Some(Expression::String(name, span, _)) = name else {
            return Vec::new();
        };
        let (Some(start), Some(end)) = (processed.mapping(span.start), processed.mapping(span.end))
        else {
            return Vec::new();
        };
        let Some((file, _)) = processed.source(start.source()) else {
            return Vec::new();
        };
        data.remote_exec_calls
            .lock()
            .expect("not poisoned")
            .push(RemoteExecCall {
                name: name.to_lowercase(),
                is_command: data.database.has_command(name),
                // Everyone is the default
                target: target.map_or(Some(0), number),
                file: file.clone(),
                span: start.original_start()..end.original_start(),
            });
        Vec::new()
    }
}

/// A number in the code, such as `-2`
#[allow(clippy::cast_possible_truncation)]
fn number(expression: &Expression) -> Option<i32> {
    match expression {
        Expression::Number(number, _) => Some(number.0 as i32),
        Expression::UnaryCommand(UnaryCommand::Minus, value, _) => Some(-number(value)?),
        _ => None,
    }
}

struct RunnerFinal;
impl LintRunner<LintData> for RunnerFinal {
    type Target = Vec<Addon>;

    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        _processed: Option<&Processed>,
        runtime: &RuntimeArguments,
        target: &Self::Target,
        _data: &LintData,
    ) -> Codes {
        // The other addons can have a `CfgRemoteExec` too
        if runtime.is_just() {
            return Vec::new();
        }
        let mut rules = Vec::new();
        let mut calls = Vec::new();
        for addon in target {
            let remote_exec = addon.build_data().remote_exec();
            let remote_exec = remote_exec.lock().expect("not poisoned");
            rules.extend(remote_exec.rules.iter().cloned());
            calls.extend(remote_exec.calls.iter().cloned());
        }
        calls.sort_by_key(|call| (call.file.as_str().to_string(), call.span.start));
        calls
            .into_iter()
            .filter_map(|call| {
                let denied = denied(&call, &rules)?;
                Some(Arc::new(CodeS72RemoteExecDenied::new(
                    call,
                    denied,
                    config.severity(),
                )) as Arc<dyn Code>)
            })
            .collect()
    }
}

/// Why none of the rules for the file allow the call
fn denied(
    call: &RemoteExecCall,
    rules: &[(Option<WorkspacePath>, RemoteExecRules)],
) -> Option<Denied> {
    // The game allows some of its own functions
    if call.name.starts_with("bis_fnc_") {
        return None;
    }
    // The rules of a mission replace the ones from addons
    let mission: Vec<_> = rules
        .iter()
        .filter(|(folder, _)| {
            folder.as_ref().is_some_and(|folder| {
                call.file
                    .as_str()
                    .strip_prefix(folder.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            })
        })
        .collect();
    let used = if mission.is_empty() {
        rules
            .iter()
            .filter(|(folder, _)| folder.is_none())
            .collect()
    } else {
        mission
    };
    let mut denied = None;
    for (_, rules) in used {
        let list = if call.is_command {
            &rules.commands
        } else {
            &rules.functions
        };
        denied = Some(list.denies(&call.name, call.target)?);
    }
    denied
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS72RemoteExecDenied {
    name: String,
    is_command: bool,
    denied: Denied,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS72RemoteExecDenied {
    fn ident(&self) -> &'static str {
        "L-S72"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#remote_exec_denied")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!(
            "clients are not allowed to remotely execute `{}`",
            self.name
        )
    }
    fn label_message(&self) -> String {
        match self.denied {
            Denied::Disabled => "nothing is allowed",
            Denied::NotListed => "not allowed",
            Denied::OnlyClients => "not allowed on the server",
            Denied::OnlyServer => "only allowed on the server",
        }
        .to_string()
    }
    fn note(&self) -> Option<String> {
        let list = if self.is_command {
            "Commands"
        } else {
            "Functions"
        };
        Some(match self.denied {
            Denied::Disabled => format!("`CfgRemoteExec >> {list}` has `mode = 0`"),
            Denied::NotListed => format!("it is not in `CfgRemoteExec >> {list}`"),
            Denied::OnlyClients | Denied::OnlyServer => {
                format!("from `allowedTargets` in `CfgRemoteExec >> {list}`")
            }
        })
    }
    fn help(&self) -> Option<String> {
        Some("this can be ignored if the code only runs on the server".to_string())
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS72RemoteExecDenied {
    #[must_use]
    pub fn new(call: RemoteExecCall, denied: Denied, severity: Severity) -> Self {
        let mut code = Self {
            name: call.name,
            is_command: call.is_command,
            denied,
            severity,
            diagnostic: None,
        };
        code.diagnostic =
            Some(Diagnostic::from_code(&code).with_label(
                Label::primary(call.file, call.span).with_message(code.label_message()),
            ));
        code
    }
}
