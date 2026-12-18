use std::sync::Arc;

use hemtt_common::{closest_value, config::LintConfig};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Label, Processed, Severity, get_span_info},
};

use crate::{
    Expression, Statements,
    analyze::{
        LintData,
        inspector::{
            Issue,
            values::{AllowedValues, UnexpectedValue},
        },
    },
};

crate::analyze::lint!(LintS60UnknownValue);

impl Lint<LintData> for LintS60UnknownValue {
    fn ident(&self) -> &'static str {
        "unknown_value"
    }
    fn sort(&self) -> u32 {
        600
    }
    fn description(&self) -> &'static str {
        "Checks for values that are not one of those a command accepts"
    }
    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **ignore**: Values to ignore, such as those your mod adds to the config

```toml
[lints.sqf.unknown_value]
options.ignore = [
    "MyMod_MarkerBrush",
]
```

### Example

**Incorrect**
```sqf
_unit setBehaviour "COMABT";
```

**Correct**
```sqf
_unit setBehaviour "COMBAT";
```

### Explanation

Some commands only accept certain strings or numbers. The game usually does nothing when it gets another one, without an error.

Values written in the arguments are checked, and so are those assigned to a variable that is then used as an argument. The case of strings is ignored, as it is by the game, and so are empty strings.

The arguments of functions are checked when [`check_function_calls`](#invalid_args) is enabled for them.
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
        _project: Option<&hemtt_common::config::ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Statements,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let ignore = match config.option("ignore") {
            Some(toml::Value::Array(ignore)) => ignore.as_slice(),
            _ => &[],
        };
        target
            .issues()
            .iter()
            .filter_map(|issue| {
                let Issue::UnexpectedValue(value) = issue else {
                    return None;
                };
                if matches!(value.allowed, AllowedValues::Range(..)) {
                    return None; // L-S61
                }
                if let Expression::String(text, _, _) = &value.value
                    && ignore.iter().any(|ignore| {
                        ignore
                            .as_str()
                            .is_some_and(|ignore| ignore.eq_ignore_ascii_case(text))
                    })
                {
                    return None;
                }
                Some(Arc::new(CodeS60UnknownValue::new(
                    value.clone(),
                    processed,
                    config.severity(),
                )) as Arc<dyn Code>)
            })
            .collect()
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS60UnknownValue {
    value: UnexpectedValue,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS60UnknownValue {
    fn ident(&self) -> &'static str {
        "L-S60"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#unknown_value")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!(
            "`{}` does not accept {}",
            self.value.command,
            self.value.value.source(false)
        )
    }
    fn label_message(&self) -> String {
        if self.value.argument.is_empty() {
            "unknown value".to_string()
        } else {
            format!("unknown value for `{}`", self.value.argument)
        }
    }
    fn note(&self) -> Option<String> {
        match &self.value.allowed {
            AllowedValues::Strings(values) => Some(format!(
                "accepted values: {}",
                values
                    .iter()
                    .map(|value| format!("\"{value}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            AllowedValues::Numbers(values) => Some(format!(
                "accepted values:{}",
                values.iter().fold(String::new(), |list, (value, desc)| {
                    desc.as_ref()
                        .and_then(|desc| desc.lines().next())
                        // markup of the wiki is not readable here
                        .filter(|desc| !desc.is_empty() && !desc.contains(['{', '[', '<', '\'']))
                        .map_or_else(
                            || format!("{list}\n  {value}"),
                            |desc| format!("{list}\n  {value}: {desc}"),
                        )
                })
            )),
            AllowedValues::Range(..) => None,
        }
    }
    fn suggestion(&self) -> Option<String> {
        let (AllowedValues::Strings(values), Expression::String(text, _, wrapper)) =
            (&self.value.allowed, &self.value.value)
        else {
            return None;
        };
        let values = values.iter().map(String::as_str).collect::<Vec<_>>();
        closest_value(text, &values).map(|value| {
            let wrapper = wrapper.as_str();
            format!("{wrapper}{value}{wrapper}")
        })
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS60UnknownValue {
    #[must_use]
    pub fn new(value: UnexpectedValue, processed: &Processed, severity: Severity) -> Self {
        let mut code = Self {
            value,
            severity,
            diagnostic: None,
        };
        code.diagnostic =
            Diagnostic::from_code_processed(&code, code.value.value.full_span(), processed)
                .map(|diagnostic| with_use(diagnostic, &code.value, processed));
        code
    }
}

/// Where a value that was assigned to a variable is used.
#[must_use]
pub fn with_use(
    diagnostic: Diagnostic,
    value: &UnexpectedValue,
    processed: &Processed,
) -> Diagnostic {
    let Some((file, span)) = value
        .used
        .as_ref()
        .and_then(|used| get_span_info(used, processed))
    else {
        return diagnostic;
    };
    diagnostic.with_label(
        Label::secondary(file, span).with_message(format!("used by `{}`", value.command)),
    )
}
