use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, Statements};

crate::analyze::lint!(LintS77CodeStringSyntax);

impl Lint<LintData> for LintS77CodeStringSyntax {
    fn ident(&self) -> &'static str {
        "code_string_syntax"
    }
    fn sort(&self) -> u32 {
        770
    }
    fn description(&self) -> &'static str {
        "Checks for code in strings that can't be parsed"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
configProperties [configFile >> "CfgWeapons", "isClass _x && {configName _x == 'rifle'"];
```

**Correct**
```sqf
configProperties [configFile >> "CfgWeapons", "isClass _x && {configName _x == 'rifle'}"];
```

### Explanation

Some commands take code as a string, like the condition of `configProperties`, the statements of `setWaypointStatements`, or the condition of `addAction`. The game only compiles it when the command runs, or even later, so a mistake in it is easy to miss.

HEMTT parses the strings that are passed to these commands, and checks the code in them like the rest of the file. This lint reports the ones that can't be parsed.

`toString` can be used to write the code without a string, which also gives it syntax highlighting. The game then has to turn the code into a string first, which takes a bit longer.

```sqf
configProperties [configFile >> "CfgWeapons", toString {isClass _x && {configName _x == "rifle"}}];
```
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
        target
            .code_strings()
            .iter()
            .filter_map(|string| {
                Some(Arc::new(CodeS77CodeStringSyntax::new(
                    string.error()?.clone(),
                    processed,
                    config.severity(),
                )) as Arc<dyn Code>)
            })
            .collect()
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS77CodeStringSyntax {
    span: Range<usize>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS77CodeStringSyntax {
    fn ident(&self) -> &'static str {
        "L-S77"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#code_string_syntax")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        "code in a string could not be parsed".to_string()
    }
    fn label_message(&self) -> String {
        "unparseable syntax".to_string()
    }
    fn note(&self) -> Option<String> {
        Some("the command runs this string as code".to_string())
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS77CodeStringSyntax {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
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
