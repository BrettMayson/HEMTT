use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{Expression, Statement, Statements, analyze::LintData};

crate::analyze::lint!(LintS80UselessStatement);

impl Lint<LintData> for LintS80UselessStatement {
    fn ident(&self) -> &'static str {
        "useless_statement"
    }
    fn sort(&self) -> u32 {
        800
    }
    fn description(&self) -> &'static str {
        "Checks for a statement that does nothing"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
"a string";
5;
true;
_unit;
[_unit, _vehicle];
{ hint "never called" };
anything // final statement is assumed to be a return and not checked
```

**Correct**
```sqf
hint "a message";
```

### Explanation

A string, number, boolean, variable, array or code block on its own does nothing.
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
        // the last statement is what the block returns, so it is not useless
        let Some((_last, rest)) = target.content().split_last() else {
            return Vec::new();
        };
        rest.iter()
            .filter_map(|statement| {
                let Statement::Expression(expression, _) = statement else {
                    return None;
                };
                let kind = match expression {
                    Expression::String(_, _, _) => "string",
                    Expression::Number(_, _) => "number",
                    Expression::Boolean(_, _) => "boolean",
                    Expression::Variable(_, _) => "variable",
                    // arrays could technically have commands inside, but still no point in making the array
                    Expression::Array(_, _) | Expression::ConsumableArray(_, _) => "array",
                    Expression::Code(_) => "code block",
                    // HashMap will also be in this list
                    _ => return None,
                };
                Some(Arc::new(CodeS80UselessStatement::new(
                    expression.full_span(),
                    kind,
                    processed,
                    config.severity(),
                )) as Arc<dyn Code>)
            })
            .collect()
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS80UselessStatement {
    kind: &'static str,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS80UselessStatement {
    fn ident(&self) -> &'static str {
        "L-S80"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#useless_statement")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!("this {} does nothing on its own", self.kind)
    }
    fn label_message(&self) -> String {
        "useless statement".to_string()
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS80UselessStatement {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        kind: &'static str,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        let mut code = Self {
            kind,
            severity,
            diagnostic: None,
        };
        code.diagnostic = Diagnostic::from_code_processed(&code, span, processed);
        code
    }
}
