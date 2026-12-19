use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, BinaryCommand, Expression, NularCommand, Statement, Statements, UnaryCommand};

crate::analyze::lint!(LintS66UnreachableCode);

impl Lint<LintData> for LintS66UnreachableCode {
    fn ident(&self) -> &'static str {
        "unreachable_code"
    }
    fn sort(&self) -> u32 {
        660
    }
    fn description(&self) -> &'static str {
        "Checks for code after a command that always leaves the scope"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
private _fnc_check = {
    throw "not implemented";
    hint "never shown";
};
{
    continue;
    deleteVehicle _x; // never runs
} forEach _vehicles;
```

### Explanation

Nothing after `throw`, `break`, `breakWith`, `breakOut`, `breakTo`, `continue` or `continueWith` runs in the same scope. This also applies to `if (true) exitWith {}`, which is sometimes left behind after testing.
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
    type Target = Statements;
    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Statements,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let content = target.content();
        let Some((index, command)) = content
            .iter()
            .enumerate()
            .find_map(|(index, statement)| Some((index, leaves_scope(statement)?)))
        else {
            return Vec::new();
        };
        let Some(next) = content.get(index + 1) else {
            return Vec::new();
        };
        let span = match next {
            Statement::Expression(expression, _) => expression.full_span(),
            _ => next.span().clone(),
        };
        vec![Arc::new(CodeS66UnreachableCode::new(
            span,
            command,
            processed,
            config.severity(),
        ))]
    }
}

/// The command that always leaves the scope the statement is in
fn leaves_scope(statement: &Statement) -> Option<&'static str> {
    let Statement::Expression(expression, _) = statement else {
        return None;
    };
    match expression {
        Expression::NularCommand(NularCommand { name }, _) => {
            find(name, &["break", "continue"])
        }
        Expression::UnaryCommand(UnaryCommand::Named(name), _, _) => find(
            name,
            &["throw", "breakWith", "breakOut", "breakTo", "continueWith"],
        ),
        Expression::BinaryCommand(BinaryCommand::Named(name), lhs, _, _) => {
            if name.eq_ignore_ascii_case("breakOut") {
                return Some("breakOut");
            }
            if name.eq_ignore_ascii_case("exitWith")
                && let Expression::UnaryCommand(UnaryCommand::Named(command), condition, _) =
                    &**lhs
                && command.eq_ignore_ascii_case("if")
                && matches!(**condition, Expression::Boolean(true, _))
            {
                return Some("if (true) exitWith");
            }
            None
        }
        _ => None,
    }
}

fn find(name: &str, commands: &[&'static str]) -> Option<&'static str> {
    commands
        .iter()
        .copied()
        .find(|command| command.eq_ignore_ascii_case(name))
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS66UnreachableCode {
    span: Range<usize>,
    command: &'static str,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS66UnreachableCode {
    fn ident(&self) -> &'static str {
        "L-S66"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#unreachable_code")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        "code is never reached".to_string()
    }
    fn label_message(&self) -> String {
        "never runs".to_string()
    }
    fn note(&self) -> Option<String> {
        Some(format!("`{}` always leaves the scope before this", self.command))
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS66UnreachableCode {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        command: &'static str,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            command,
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
