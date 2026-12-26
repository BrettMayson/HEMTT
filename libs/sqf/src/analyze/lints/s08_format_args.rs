use std::{cmp::Ordering, ops::Range, sync::Arc};

use hemtt_common::config::LintConfig;
use hemtt_workspace::{lint::{AnyLintRunner, Lint, LintRunner}, reporting::{Code, Codes, Diagnostic, Processed, Severity}};

use crate::{analyze::LintData, Expression, UnaryCommand};

crate::analyze::lint!(LintS08FormatArgs);

impl Lint<LintData> for LintS08FormatArgs {
    fn ident(&self) -> &'static str {
        "format_args"
    }

    fn sort(&self) -> u32 {
        80
    }

    fn description(&self) -> &'static str {
        "Checks for format commands with incorrect argument counts"
    }

    fn documentation(&self) -> &'static str {
r#"### Example

**Incorrect**
```sqf
private _text = format ["%1", "Hello", "World"];
```
**Correct**
```sqf
private _text = format ["%1", "Hello World"];
```
**Incorrect**
```sqf
private _text = format ["%1 %2", "Hello World"];
```
**Correct**
```sqf
private _text = format ["%1 %2", "Hello", "World"];
```

### Explanation

The `format` and `formatText` commands requires the correct number of arguments to match the format string."#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::error()
    }

    fn minimum_severity(&self) -> Severity {
        Severity::Warning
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
        processed: Option<&hemtt_workspace::reporting::Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Self::Target,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Expression::UnaryCommand(UnaryCommand::Named(name), expression, _) = target else {
            return Vec::new();
        };
        if !name.eq_ignore_ascii_case("format") && !name.eq_ignore_ascii_case("formattext") {
            return Vec::new();
        }
        let Expression::Array(args, _) = &**expression else {
            return Vec::new();
        };
        if args.is_empty() {
            return vec![Arc::new(CodeS08FormatArgs::new(
                expression.full_span(),
                "format string: empty array".to_string(),
                "needs a format string",
                processed,
                config.severity(),
            ))];
        }
        let Expression::String(format, _, _) = &args[0] else {
            return Vec::new();
        };
    
        #[allow(clippy::option_if_let_else)]
        if let Some((problem, label)) = get_format_problem(format, args.len() - 1) {
            vec![Arc::new(CodeS08FormatArgs::new(
                target.full_span(),
                problem,
                label,
                processed,
                config.severity(),
            ))]
        } else {
            Vec::new()
        }
    }
}

#[must_use]
fn get_format_problem(input: &str, extra_args: usize) -> Option<(String, &'static str)> {
    let format = format!("{input} "); // add extra terminator

    let mut tokens: Vec<usize> = Vec::new();
    let mut token_active = false;
    let mut token_start = 0;
    for (i, c) in format.chars().enumerate() {
        let outside_token = !token_active || i > token_start;
        if token_active && !c.is_ascii_digit() {
            token_active = false;
            if i > token_start {
                let token_value = format
                    .chars()
                    .take(i)
                    .skip(token_start)
                    .collect::<String>()
                    .parse()
                    .unwrap_or_default();
                tokens.push(token_value);
            } else if c != '%' {
                return Some((
                    format!("format string: non-escaped \"%\" [at index {token_start}]"),
                    "use `%%` for a percent sign",
                ));
            }
        }
        if !token_active && c == '%' && outside_token {
            token_active = true;
            token_start = i + 1;
        }
    }
    let max_index = *tokens.iter().max().unwrap_or(&0);

    match extra_args.cmp(tokens.iter().max().unwrap_or(&0)) {
        Ordering::Less => Some((
            format!("format string: undefined tokens [used \"%{max_index}\", passed {extra_args}]"),
            "not enough arguments",
        )),
        Ordering::Greater => Some((
            format!("format string: unused args [used \"%{max_index}\", passed {extra_args}]"),
            "too many arguments",
        )),
        Ordering::Equal => {
            if max_index > tokens.len() {
                Some((
                    format!(
                        "format string: skipped tokens [used \"%{max_index}\", but only {} token{}]",
                        tokens.len(),
                        if tokens.len() == 1 { "" } else { "s" }
                    ),
                    "not every argument is used",
                ))
            } else {
                None
            }
        }
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS08FormatArgs {
    span: Range<usize>,
    problem: String,
    label: &'static str,

    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS08FormatArgs {
    fn ident(&self) -> &'static str {
        "L-S08"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#format_args")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        self.problem.clone()
    }

    fn label_message(&self) -> String {
        self.label.to_string()
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS08FormatArgs {
    #[must_use]
    pub fn new(span: Range<usize>, problem: String, label: &'static str, processed: &Processed, severity: Severity) -> Self {
        Self {
            span,
            problem,
            label,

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
