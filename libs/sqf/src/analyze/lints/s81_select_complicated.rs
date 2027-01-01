use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{BinaryCommand, Expression, UnaryCommand, analyze::LintData};

crate::analyze::lint!(LintS81SelectComplicated);

impl Lint<LintData> for LintS81SelectComplicated {
    fn ident(&self) -> &'static str {
        "select_complicated"
    }
    fn sort(&self) -> u32 {
        810
    }
    fn description(&self) -> &'static str {
        "Checks for `[] select x` when the array contains commands"
    }
    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **threshold**: Roughly how "complicated" the array elements are allowed to be before triggering the lint (approx 1 per command)

```toml
[lints.sqf.select_complicated]
enabled = true              # lint is pedantic only by default
options.threshold = 1       # 1 is minimum and default
```

 ### Example

**Incorrect**
```sqf
private _label = [name _unit, rank _unit] select (_unit isKindOf "Officer");
```

**Correct**
```sqf
private _label = if (_unit isKindOf "Officer") then { rank _unit } else { name _unit };
```

### Explanation

`select` evaluates all elements in the array, even though only one result is used.
"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::help().with_enabled(hemtt_common::config::LintEnabled::Pedantic)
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
        target: &Self::Target,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Expression::BinaryCommand(cmd, lhs, rhs, _) = target else {
            return Vec::new();
        };
        // Ignore slices or conditional selects as there may be legit uses
        if matches!(&**rhs, Expression::Array(_, _)) || matches!(&**rhs, Expression::Code(_)) {
            return Vec::new();
        }
        if !(matches!(cmd, BinaryCommand::Select)
            || matches!(cmd, BinaryCommand::Named(name) if name.eq_ignore_ascii_case("select")))
        {
            return Vec::new();
        }
        let Expression::Array(elements, _) = &**lhs else {
            return Vec::new();
        };
        let threshold = config
            .option("threshold")
            .and_then(toml::Value::as_integer)
            .unwrap_or_default()
            .max(1);
        let cost = elements.iter().map(expression_cost).sum::<i64>();
        if cost < threshold {
            return Vec::new();
        }
        vec![Arc::new(CodeS81SelectComplicated::new(
            target.full_span(),
            elements.len(),
            cost,
            config.severity(),
            processed,
        ))]
    }
}

/// Get relative cost of evaluating the expression
fn expression_cost(expr: &Expression) -> i64 {
    match expr {
        // negative number literals are parsed as a unary command
        Expression::UnaryCommand(UnaryCommand::Minus, inner, _)
            if matches!(**inner, Expression::Number(_, _)) =>
        {
            0
        }
        Expression::NularCommand(ncmd, _) if ncmd.is_constant() => 0,
        // Any other command
        Expression::NularCommand(_, _) => 1,
        Expression::UnaryCommand(_, rhs, _) => 1 + expression_cost(rhs),
        Expression::BinaryCommand(_, lhs, rhs, _) => {
            1 + expression_cost(lhs) + expression_cost(rhs)
        }
        Expression::Array(elements, _) => {
            elements.iter().map(expression_cost).sum()
        }
        _ => 0,
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS81SelectComplicated {
    span: Range<usize>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
    len: usize,
    cost: i64,
}

impl Code for CodeS81SelectComplicated {
    fn ident(&self) -> &'static str {
        "L-S81"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#select_complicated")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        "using `select` on an array of commands".to_string()
    }
    fn label_message(&self) -> String {
        match self.len {
            0 | 1 => "Why are you using `select` on a small array???".to_string(),
            2 => "replace with if/else".to_string(),
            _ => format!("replace with switch for {} elements", self.len),
        }
    }
    fn note(&self) -> Option<String> {
        Some(format!("All elements are always evaluated with a relative cost of {}", self.cost))
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS81SelectComplicated {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        len: usize,
        cost: i64,
        severity: Severity,
        processed: &Processed,
    ) -> Self {
        Self {
            span,
            severity,
            diagnostic: None,
            len,
            cost,
        }
        .generate_processed(processed)
    }
    fn generate_processed(mut self, processed: &Processed) -> Self {
        self.diagnostic = Diagnostic::from_code_processed(&self, self.span.clone(), processed);
        self
    }
}
