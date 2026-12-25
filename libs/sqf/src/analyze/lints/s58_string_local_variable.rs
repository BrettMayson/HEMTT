use std::{ops::Range, sync::Arc};

use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{BinaryCommand, Expression, analyze::LintData};

crate::analyze::lint!(LintS58StringLocalVariable);

impl Lint<LintData> for LintS58StringLocalVariable {
    fn ident(&self) -> &'static str {
        "string_local_variable"
    }

    fn sort(&self) -> u32 {
        580
    }

    fn description(&self) -> &'static str {
        "Checks for a quoted local variable name compared with a literal"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
if (_languageKey isEqualTo "" || {"_languageName" isEqualTo ""}) exitWith {false};
```
**Correct**
```sqf
if (_languageKey isEqualTo "" || {_languageName isEqualTo ""}) exitWith {false};
```

### Explanation

`"_languageName"` is a string, not the variable `_languageName`. Comparing it with another literal
always gives the same result, so the check never does anything. The quotes were almost
certainly a mistake.
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

/// A string that is shaped like a local variable name, `_name`
fn local_variable_name(expr: &Expression) -> Option<(&str, &Range<usize>)> {
    let Expression::String(value, span, _) = expr else {
        return None;
    };
    let mut chars = value.chars();
    if chars.next() != Some('_') {
        return None;
    }
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    if !value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some((value, span))
}

const fn is_literal(expr: &Expression) -> bool {
    matches!(
        expr,
        Expression::String(..) | Expression::Number(..) | Expression::Boolean(..)
    )
}

fn is_comparison(cmd: &BinaryCommand) -> bool {
    match cmd {
        BinaryCommand::Eq | BinaryCommand::NotEq => true,
        BinaryCommand::Named(name) => ["isEqualTo", "isNotEqualTo"]
            .iter()
            .any(|candidate| name.eq_ignore_ascii_case(candidate)),
        _ => false,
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
        let Expression::BinaryCommand(cmd, lhs, rhs, _) = target else {
            return Vec::new();
        };
        if !is_comparison(cmd) {
            return Vec::new();
        }
        let found = match (local_variable_name(lhs), local_variable_name(rhs)) {
            (Some(name), _) if is_literal(rhs) => name,
            (_, Some(name)) if is_literal(lhs) => name,
            _ => return Vec::new(),
        };
        vec![Arc::new(CodeS58StringLocalVariable::new(
            found.1.clone(),
            found.0.to_string(),
            config.severity(),
            processed,
        ))]
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS58StringLocalVariable {
    span: Range<usize>,
    name: String,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS58StringLocalVariable {
    fn ident(&self) -> &'static str {
        "L-S58"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#string_local_variable")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        format!(
            "`\"{}\"` is a string, comparing it with a literal always gives the same result",
            self.name
        )
    }

    fn label_message(&self) -> String {
        "string, not a variable".to_string()
    }

    fn help(&self) -> Option<String> {
        Some(format!("did you mean the variable `{}`?", self.name))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS58StringLocalVariable {
    #[must_use]
    pub fn new(span: Range<usize>, name: String, severity: Severity, processed: &Processed) -> Self {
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
