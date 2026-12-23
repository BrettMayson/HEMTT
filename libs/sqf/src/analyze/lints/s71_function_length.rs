use std::{collections::HashSet, ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments, LintEnabled};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, Statement, Statements};

crate::analyze::lint!(LintS71FunctionLength);

impl Lint<LintData> for LintS71FunctionLength {
    fn ident(&self) -> &'static str {
        "function_length"
    }
    fn sort(&self) -> u32 {
        710
    }
    fn description(&self) -> &'static str {
        "Checks for files with too many lines of code"
    }
    fn documentation(&self) -> &'static str {
        r"### Configuration

- **max**: The most lines of code a file can have. Comments and empty lines are not counted. Default is 250.

```toml
[lints.sqf.function_length]
options.max = 250
```

### Explanation

Long functions are hard to understand and to change. They can usually be split into multiple functions.
"
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::help().with_enabled(LintEnabled::Pedantic)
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
        // Code blocks are also `Statements`, only the one of the whole file has all of the source
        if target.source().len() != processed.as_str().len() {
            return Vec::new();
        }
        let max = config
            .option("max")
            .and_then(toml::Value::as_integer)
            .and_then(|max| usize::try_from(max).ok())
            .unwrap_or(250);
        let lines = lines_of_code(processed);
        if lines <= max {
            return Vec::new();
        }
        let Some(first) = target.content().first() else {
            return Vec::new();
        };
        let start = match first {
            Statement::Expression(expression, _) => expression.full_span().start,
            _ => first.span().start,
        };
        vec![Arc::new(CodeS71FunctionLength::new(
            start..start + 1,
            lines,
            max,
            processed,
            config.severity(),
        ))]
    }
}

/// Lines of the file itself that have code, without comments and what is included
fn lines_of_code(processed: &Processed) -> usize {
    let Some((file, _)) = processed.sources().first() else {
        return 0;
    };
    let mut lines = HashSet::new();
    let mut offset = 0;
    for line in processed.as_str().split_inclusive('\n') {
        let indent = line.len() - line.trim_start().len();
        if indent < line.len()
            && let Some(mapping) = processed.mapping(offset + indent)
            && mapping.original().path() == file
        {
            lines.insert(mapping.original().start().1.0);
        }
        offset += line.len();
    }
    lines.len()
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS71FunctionLength {
    span: Range<usize>,
    lines: usize,
    max: usize,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS71FunctionLength {
    fn ident(&self) -> &'static str {
        "L-S71"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#function_length")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!("file has {} lines of code", self.lines)
    }
    fn label_message(&self) -> String {
        format!("more than {}", self.max)
    }
    fn help(&self) -> Option<String> {
        Some("split it into multiple functions".to_string())
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS71FunctionLength {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        lines: usize,
        max: usize,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            lines,
            max,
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
