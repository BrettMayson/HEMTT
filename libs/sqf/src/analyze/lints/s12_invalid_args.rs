use crate::{
    Statements,
    analyze::{
        LintData,
        inspector::{InvalidArgs, Issue, project_functions::InvalidCall},
    },
};
use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    addons::Addon,
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Label, Processed, Severity},
};
use std::sync::Arc;

crate::analyze::lint!(LintS12InvalidArgs);

impl Lint<LintData> for LintS12InvalidArgs {
    fn ident(&self) -> &'static str {
        "invalid_args"
    }
    fn sort(&self) -> u32 {
        120
    }
    fn description(&self) -> &'static str {
        "Checks for arguments of a type that the command does not accept"
    }
    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **header_regex**: Read the types of arguments and return values from the header comments of your functions. Can be `ace`, `cba`, or a regular expression. Default: none
- **header_line_regex**: Matches a line of the arguments, required when `header_regex` is a regular expression
- **check_function_calls**: Check the arguments passed to functions. Can be a list of prefixes, with or without a `*` at the end, or `true` for every known function. Default: `false`

```toml
[lints.sqf.invalid_args]
options.header_regex = "ace"
options.check_function_calls = ["myproject_", "cba_", "bis_fnc_"]
```

### Example

**Incorrect**
```sqf
(vehicle player) setFuel true; // bad args: takes number 0-1
if (getPos player != [0, 0, 0]) then {}; // arrays can't be compared with `==` or `!=`
if (1 == "1") then {}; // `==` and `!=` can't compare different types
player setPosASL [0, 5]; // this position needs three numbers
```

**Correct**
```sqf
if (getPos player isNotEqualTo [0, 0, 0]) then {};
```

### Explanation

Checks correct syntax usage.

`==` and `!=` can't compare arrays, code or hashmaps, or values of two different types, `isEqualTo` and `isNotEqualTo` can.

The contents of arrays are checked too, such as the three numbers of a position or the four of a color.

### Function Headers

With `header_regex`, the default values in `params` and the use of arguments are checked against the header. The [`invalid_return_type`](#invalid_return_type) lint uses it to check the return value. `ace` is the format used by [ACE3](https://ace3.acemod.org/wiki/development/coding-guidelines), and `cba` the one used by [CBA A3](https://github.com/CBATeam/CBA_A3).

```sqf
/*
 * Arguments:
 * 0: Unit <OBJECT>
 * 1: Speed <NUMBER> (default: 10)
 *
 * Return Value:
 * Was bananized <BOOL>
 */
params ["_unit", ["_speed", "fast", [""]]]; // the header says this is a number
```

A regular expression needs the named groups `arg` for the arguments and `ret` for the return value. `header_line_regex` needs the named group `info`, and can have `index`.

### Function Calls

With `check_function_calls`, calls to the functions of Arma 3, ACE3, ACRE2, CBA A3, TFAR and Zeus Enhanced are checked against their documentation, which is not always accurate.

Calls to the functions of your project are checked against their headers, when `header_regex` is also set.

```sqf
[player, "fast"] call myproject_main_fnc_bananize; // the header says the speed is a number
```

Arguments that can be left out need `(optional)` or `(default: ...)` in the header. The functions must be in files named `fnc_name.sqf` or `fn_name.sqf`, and be defined with CBA's `PREP` macros or `CfgFunctions`. These calls are reported by `hemtt check` and builds, but not yet in the editor.

### Ignoring False Positives

If a variable usage is complicated and causing a false positive, you can add a #pragma to ignore the warning.

```sqf
if (something) then { CouldBeNumberOrString = 5;};        // Lint will assume the variable is a number
if (otherthing) then { y = CouldBeNumberOrString + "c";}; // Throws: Invalid arguments to command `[B:+]`

// But the var could actually be set to a string from a different scope, so ignore this specific warning with:
#pragma hemtt ignore_variables ["CouldBeNumberOrString"]  // Lint will now assume the variable could be anything
```"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }
    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner), Box::new(RunnerProject)]
    }
}

pub struct Runner;
impl LintRunner<LintData> for Runner {
    type Target = Statements;
    fn run(
        &self,
        _project: Option<&hemtt_common::config::ProjectConfig>,
        config: &hemtt_common::config::LintConfig,
        processed: Option<&hemtt_workspace::reporting::Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Statements,
        _data: &LintData,
    ) -> hemtt_workspace::reporting::Codes {
        if target.issues().is_empty() {
            return Vec::new();
        }
        let Some(processed) = processed else {
            return Vec::new();
        };
        let mut errors: Codes = Vec::new();
        for issue in target.issues() {
            if let Issue::InvalidArgs {
                command, variant, ..
            } = issue
            {
                errors.push(Arc::new(CodeS12InvalidArgs::new(
                    command.to_owned(),
                    variant.clone(),
                    config.severity(),
                    processed,
                )));
            }
        }
        errors
    }
}

/// Calls to the project's own functions, once every file has been checked
struct RunnerProject;
impl LintRunner<LintData> for RunnerProject {
    type Target = Vec<Addon>;
    fn run(
        &self,
        _project: Option<&hemtt_common::config::ProjectConfig>,
        config: &hemtt_common::config::LintConfig,
        _processed: Option<&hemtt_workspace::reporting::Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Vec<Addon>,
        data: &LintData,
    ) -> hemtt_workspace::reporting::Codes {
        data.project_functions
            .invalid_calls(target)
            .into_iter()
            .map(|call| -> Arc<dyn Code> {
                Arc::new(CodeS12InvalidArgs::from_project_call(
                    call,
                    config.severity(),
                ))
            })
            .collect()
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS12InvalidArgs {
    command: String,
    variant: InvalidArgs,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS12InvalidArgs {
    fn ident(&self) -> &'static str {
        "L-S12"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#invalid_args")
    }
    fn message(&self) -> String {
        self.variant.message(&self.command)
    }
    fn label_message(&self) -> String {
        self.variant.label_message()
    }
    fn note(&self) -> Option<String> {
        Some(self.variant.note())
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS12InvalidArgs {
    #[must_use]
    pub fn new(
        command: String,
        variant: InvalidArgs,
        severity: Severity,
        processed: &Processed,
    ) -> Self {
        Self {
            command,
            variant,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
    fn from_project_call(call: InvalidCall, severity: Severity) -> Self {
        let mut code = Self {
            command: call.name,
            variant: call.variant,
            severity,
            diagnostic: None,
        };
        let mut diag = Diagnostic::from_code(&code)
            .with_label(Label::primary(call.path, call.range).with_message(code.label_message()));
        diag.help.push(format!(
            "the expected types are from the header of `{}`",
            call.header
        ));
        code.diagnostic = Some(diag);
        code
    }
    fn generate_processed(mut self, processed: &Processed) -> Self {
        let diag = Diagnostic::from_code_processed(&self, self.variant.span(), processed);
        if let Some(mut diag) = diag {
            if let InvalidArgs::DefaultDifferentType {
                default: Some(default),
                ..
            } = &self.variant
            {
                let map = processed
                    .mapping(default.start)
                    .expect("mapping should exist");
                let file = processed.source(map.source()).expect("source should exist");
                diag.labels.push(
                    hemtt_workspace::reporting::Label::secondary(
                        file.0.clone(),
                        map.original_start()..map.original_start() + default.len(),
                    )
                    .with_message("expected types"),
                );
            }
            self.diagnostic = Some(diag);
        }
        self
    }
}
