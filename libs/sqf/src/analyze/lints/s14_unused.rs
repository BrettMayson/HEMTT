use crate::{
    analyze::{
        inspector::{Issue, VarSource},
        LintData,
    },
    BinaryCommand, Expression, Statements, UnaryCommand,
};
use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};
use std::{collections::HashSet, ops::Range, sync::Arc};

crate::analyze::lint!(LintS14Unused);

impl Lint<LintData> for LintS14Unused {
    fn ident(&self) -> &'static str {
        "unused"
    }
    fn sort(&self) -> u32 {
        140
    }
    fn description(&self) -> &'static str {
        "Unused Var"
    }
    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **check_params**: Checks for unused variables in `params` arrays. Default: false
- **check_calls**: Also report variables when a function is called after they are set. Functions can read the variables of the code that calls them, so these might be used. Default: only with `--pedantic`

```toml
[lints.sqf.unused]
options.check_params = true
options.check_calls = true
```

### Example

**Incorrect**
```sqf
private _z = 5; // and never used
```

### Explanation

Checks for variables that are never used.

Variables that are in the source but not in the code that is left after preprocessing, like in `TRACE_1("",_z)` without debug mode, are not reported. Neither are variables that are mentioned in a string that could be code. Strings that are known to be code, like the condition of `configProperties`, are checked like other code.

### Ignoring False Positives

You can add a #pragma to ignore the warning for specific variables.

```sqf
#pragma hemtt ignore_variables ["_z"]
private _z = 5; // and never used
```"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::help()
    }
    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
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
        runtime: &hemtt_common::config::RuntimeArguments,
        target: &Statements,
        _data: &LintData,
    ) -> hemtt_workspace::reporting::Codes {
        if target.issues().is_empty() {
            return Vec::new();
        }
        let Some(processed) = processed else {
            return Vec::new();
        };

        let check_params = if let Some(toml::Value::Boolean(b)) = config.option("check_params") {
            *b
        } else {
            false
        };
        let check_calls = config
            .option("check_calls")
            .and_then(toml::Value::as_bool)
            .unwrap_or_else(|| runtime.is_pedantic());
        let code_in_strings = code_in_strings(target);
        let last_call = if check_calls { None } else { last_call(target) };
        let mut errors: Codes = Vec::new();
        for issue in target.issues() {
            if let Issue::Unused(var, source, overwritten) = issue {
                match source {
                    VarSource::Assignment(_, _) => {}
                    VarSource::Params(_) => {
                        if !check_params {
                            continue;
                        }
                    }
                    _ => {
                        continue;
                    }
                }
                let range = source.get_range().unwrap_or_default();
                let set_at = match source {
                    VarSource::Assignment(_, value) => value.end,
                    _ => range.end,
                };
                if last_call.is_some_and(|call| call > set_at)
                    // `_x` in a string is set by the command that runs it
                    || !var.eq_ignore_ascii_case("_x")
                        && code_in_strings
                            .iter()
                            .any(|code| !mentions(code, var).is_empty())
                    || removed_by_preprocessor(processed, var, range.start)
                {
                    continue;
                }
                errors.push(Arc::new(CodeS14Unused::new(
                    range,
                    var.to_owned(),
                    *overwritten,
                    config.severity(),
                    processed,
                )));
            }
        }
        errors
    }
}

/// Where the last call of a function is, which can use the variables of the code that calls it
fn last_call(statements: &Statements) -> Option<usize> {
    statements
        .walk_expressions()
        .into_iter()
        .filter_map(|expression| match expression {
            Expression::UnaryCommand(UnaryCommand::Named(name), code, span)
            | Expression::BinaryCommand(BinaryCommand::Named(name), _, code, span)
                if name.eq_ignore_ascii_case("call") && !matches!(**code, Expression::Code(_)) =>
            {
                Some(span.start)
            }
            _ => None,
        })
        .max()
}

/// Strings that may be code.
///
/// The ones that are known to be code are not included, what they use is already found by the inspector.
///
/// Only the name of a variable is not code, that is how `params` and `private` declare them.
fn code_in_strings(statements: &Statements) -> Vec<Arc<str>> {
    let checked = statements
        .code_strings()
        .iter()
        .filter(|code| code.code().is_some())
        .map(|code| code.span().clone())
        .collect::<HashSet<_>>();
    statements
        .walk_expressions()
        .into_iter()
        .filter_map(|expression| match expression {
            Expression::String(content, span, _)
                if !checked.contains(span)
                    && content.contains('_')
                    && content.contains(|c: char| !c.is_ascii_alphanumeric() && c != '_') =>
            {
                Some(content.clone())
            }
            _ => None,
        })
        .collect()
}

/// If the file mentions the variable more often than the code that is left after preprocessing.
///
/// Debug macros expand to nothing in normal builds, so what is only used in them looks unused.
fn removed_by_preprocessor(processed: &Processed, var: &str, at: usize) -> bool {
    let Some(mapping) = processed.mapping(at) else {
        return false;
    };
    let Some((file, source)) = processed.source(mapping.source()) else {
        return false;
    };
    // once per place in the file, what a macro repeats is only written once
    let remaining = mentions(processed.as_str(), var)
        .into_iter()
        .filter_map(|offset| {
            // mappings are by character
            let offset = processed.as_str()[..offset].chars().count();
            let mapping = processed.mapping(offset)?;
            (mapping.original().path() == file).then(|| mapping.original_start())
        })
        .collect::<HashSet<_>>();
    mentions(&without_comments(source), var).len() > remaining.len()
}

/// Byte offsets of a variable, upper and lower case are the same
fn mentions(source: &str, var: &str) -> Vec<usize> {
    let source = source.to_ascii_lowercase();
    let var = var.to_ascii_lowercase();
    let part_of_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    source
        .match_indices(&var)
        .filter(|(start, _)| {
            !source[..*start].ends_with(part_of_name)
                && !source[start + var.len()..].starts_with(part_of_name)
        })
        .map(|(start, _)| start)
        .collect()
}

fn without_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    let mut quote = None;
    while let Some(c) = rest.chars().next() {
        if quote.is_none() {
            let end = if rest.starts_with("//") {
                Some(rest.find('\n').unwrap_or(rest.len()))
            } else if rest.starts_with("/*") {
                Some(rest.find("*/").map_or(rest.len(), |end| end + 2))
            } else {
                None
            };
            if let Some(end) = end {
                out.push(' ');
                rest = &rest[end..];
                continue;
            }
        }
        if c == '"' || c == '\'' {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(c);
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS14Unused {
    span: Range<usize>,
    variable: String,
    overwritten: bool,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS14Unused {
    fn ident(&self) -> &'static str {
        "L-S14"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#unused")
    }
    fn message(&self) -> String {
        format!("Unused variable `{}`", self.variable)
    }
    fn label_message(&self) -> String {
        String::from("unused variable")
    }
    fn note(&self) -> Option<String> {
        if self.overwritten {
            Some(String::from("variable overwritten before being used"))
        } else {
            None
        }
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS14Unused {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        variable: String,
        overwritten: bool,
        severity: Severity,
        processed: &Processed,
    ) -> Self {
        Self {
            span,
            variable,
            overwritten,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
    fn generate_processed(mut self, processed: &Processed) -> Self {
        self.diagnostic = Diagnostic::from_code_processed(&self, self.span.clone(), processed)
            .map(Diagnostic::set_unnecessary);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::{mentions, without_comments};

    #[test]
    fn mentions_of_a_variable() {
        assert_eq!(mentions("_a = _ab + _A; b_a", "_a"), [0, 11]);
    }

    #[test]
    fn comments_are_not_code() {
        assert_eq!(
            without_comments("a /* b */ c // d\n\"// e\" 'f\"/*' g"),
            "a   c  \n\"// e\" 'f\"/*' g"
        );
    }
}
