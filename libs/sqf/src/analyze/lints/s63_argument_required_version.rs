use std::sync::Arc;

use arma3_wiki::model::Version;
use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Label, Processed, Severity},
};

use crate::{
    Statements,
    analyze::{
        LintData,
        inspector::{
            Issue,
            values::{NewerUsage, Usage},
        },
    },
};

crate::analyze::lint!(LintS63ArgumentRequiredVersion);

impl Lint<LintData> for LintS63ArgumentRequiredVersion {
    fn ident(&self) -> &'static str {
        "argument_required_version"
    }
    fn sort(&self) -> u32 {
        630
    }
    fn description(&self) -> &'static str {
        "Checks for arguments that require a newer version than specified in CfgPatches"
    }
    fn documentation(&self) -> &'static str {
        r"### Example

**Incorrect**
```hpp
class CfgPatches {
    class MyAddon {
        units[] = {};
        weapons[] = {};
        requiredVersion = 2.00;
    };
};
```
```sqf
_unit setDamage [1, true, _killer]; // `killer` was added in 2.12
```

### Explanation

Commands sometimes get new arguments, values, or other ways to call them. Older versions of the game ignore them or show an error.

Commands that are newer themselves are reported by [`required_version`](#required_version).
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
    type Target = Statements;
    fn run(
        &self,
        _project: Option<&hemtt_common::config::ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Statements,
        data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Some((required, path, span)) = data
            .addon
            .as_ref()
            .and_then(|addon| addon.build_data().required_version())
        else {
            return Vec::new();
        };
        let required = Version::new(
            u8::try_from(required.major()).unwrap_or_default(),
            u8::try_from(required.minor()).unwrap_or_default(),
        );
        target
            .issues()
            .iter()
            .filter_map(|issue| {
                let Issue::NewerUsage(usage) = issue else {
                    return None;
                };
                (required < usage.version).then(|| {
                    Arc::new(CodeS63ArgumentRequiredVersion::new(
                        usage.clone(),
                        Label::secondary(path.clone(), span.clone()),
                        required,
                        processed,
                        config.severity(),
                    )) as Arc<dyn Code>
                })
            })
            .collect()
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS63ArgumentRequiredVersion {
    usage: NewerUsage,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS63ArgumentRequiredVersion {
    fn ident(&self) -> &'static str {
        "L-S63"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#argument_required_version")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        let NewerUsage {
            command, version, ..
        } = &self.usage;
        match &self.usage.usage {
            Usage::Syntax => format!("this syntax of `{command}` requires version {version}"),
            Usage::Argument(name) => {
                format!("argument `{name}` of `{command}` requires version {version}")
            }
            Usage::Type(typ) => {
                format!("using type {typ} with `{command}` requires version {version}")
            }
            Usage::Value(value) => {
                format!("using {value} with `{command}` requires version {version}")
            }
        }
    }
    fn label_message(&self) -> String {
        format!("requires version {}", self.usage.version)
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS63ArgumentRequiredVersion {
    #[must_use]
    pub fn new(
        usage: NewerUsage,
        config: Label,
        required: Version,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        let mut code = Self {
            usage,
            severity,
            diagnostic: None,
        };
        let message = if required.major() == 0 && required.minor() == 0 {
            "`CfgPatches` entry doesn't specify `requiredVersion`".to_string()
        } else {
            format!("`CfgPatches` entry requires version {required}")
        };
        code.diagnostic =
            Diagnostic::from_code_processed(&code, code.usage.span.clone(), processed)
                .map(|diag| diag.with_label(config.with_message(message)));
        code
    }
}
