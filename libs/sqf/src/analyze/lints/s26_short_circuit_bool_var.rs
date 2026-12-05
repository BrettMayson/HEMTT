use std::{ops::Range, sync::Arc};

use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{BinaryCommand, Expression, Statement, UnaryCommand, analyze::{LintData, pattern_collect}};

crate::analyze::lint!(LintS26ShortCircuitBoolVar);

impl Lint<LintData> for LintS26ShortCircuitBoolVar {
    fn ident(&self) -> &'static str {
        "short_circuit_bool_var"
    }

    fn sort(&self) -> u32 {
        260
    }

    fn description(&self) -> &'static str {
        "Checks for inefficent short ciruit evaulation"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
if (_test1 && {_test2}) then { };
if (_test1 && {_a isEqualTo _b}) then { };
```
**Correct**
```sqf
if (_test1 && _test2) then { };
if (_test1 && _a isEqualTo _b) then { };
```

### Explanation

Short circuit evaluation is not free: the right hand side is a code block that has to be
created and called. When the right hand side is just a boolean variable, or a comparison
between simple values, evaluating it eagerly is cheaper than the short circuit that skips it.

Comparisons are only reported when both sides are simple values (a variable, number, string
or boolean). A comparison that calls a command is left alone, because the short circuit is
often guarding it:
```sqf
if (count _array > 0 && {_array select 0 isEqualTo "x"}) then { }; // not reported
```

A short circuit after a type check of the same variable is also left alone when it uses the
variable as a bool or in `==`, `!=`, `<`, `>`, `<=` or `>=`, because those error on a value of
the wrong type:
```sqf
if (_x isEqualType "" && {_x != ""}) then { }; // not reported
```

False positives are possible if a variable could be undefined, e.g.:
```sqf
someLogic = !isNil "z";
someLogic && {z}
```
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::help().with_enabled(hemtt_common::config::LintEnabled::Pedantic)
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

/// Comparisons that are cheaper to evaluate eagerly than to short circuit around.
fn is_comparison(cmd: &BinaryCommand) -> bool {
    match cmd {
        BinaryCommand::Eq
        | BinaryCommand::NotEq
        | BinaryCommand::Greater
        | BinaryCommand::Less
        | BinaryCommand::GreaterEq
        | BinaryCommand::LessEq => true,
        BinaryCommand::Named(name) => [
            "isEqualTo",
            "isNotEqualTo",
            "isEqualRef",
            "isNotEqualRef",
            "isEqualType",
        ]
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate)),
        _ => false,
    }
}

/// Commands that check the type of their left hand side
fn is_type_check(cmd: &str) -> bool {
    [
        "isEqualType",
        "isEqualTypeAny",
        "isEqualTypeAll",
        "isEqualTypeArray",
        "isEqualTypeParams",
    ]
    .iter()
    .any(|candidate| cmd.eq_ignore_ascii_case(candidate))
}

/// Comparisons that error when the two sides are different types, unlike `isEqualTo` and friends
const fn errors_on_type_mismatch(cmd: &BinaryCommand) -> bool {
    matches!(
        cmd,
        BinaryCommand::Eq
            | BinaryCommand::NotEq
            | BinaryCommand::Greater
            | BinaryCommand::Less
            | BinaryCommand::GreaterEq
            | BinaryCommand::LessEq
    )
}

/// The lowercase name of a variable expression
fn variable_name(expr: &Expression) -> Option<String> {
    if let Expression::Variable(name, _) = expr {
        Some(name.to_lowercase())
    } else {
        None
    }
}

/// A value that can be evaluated without calling a command, so it cannot error or have side effects.
fn is_simple_operand(expr: &Expression, nil_vars: &[String]) -> bool {
    match expr {
        Expression::Variable(var_name, _) => {
            !nil_vars.contains(&var_name.to_lowercase())
        }
        Expression::Number(..) | Expression::String(..) | Expression::Boolean(..) => true,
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
        let Expression::BinaryCommand(cmd, left, right, _) = target else {
            return Vec::new();
        };
        if !(matches!(cmd, BinaryCommand::Or) || matches!(cmd, BinaryCommand::And)) {
            return Vec::new();
        }
        let Expression::Code(statements)= &**right else {
            return Vec::new();
        };
        if statements.content().len() != 1 { 
            return Vec::new()
        }
        let Statement::Expression(ref inner, ref range) = statements.content()[0] else {
            return Vec::new();
        };
        let nil_vars = pattern_collect(left.as_ref(), &|expr: &Expression| -> Option<String> {
            if let Expression::UnaryCommand(UnaryCommand::Named(cmd), nil_rhs, _) = expr
                && cmd.as_str().eq_ignore_ascii_case("isNil")
                    && let Expression::String(isnil_input_str, _, _) = nil_rhs.as_ref() {
                        return Some(isnil_input_str.to_lowercase());
                    }
            None
        });
        // Variables the left side type checks, e.g. `_x isEqualType ""` or `typeName _x == "STRING"`.
        // Using a value of the wrong type as a bool, or in `==` `<` etc., errors, so the short
        // circuit is load bearing there
        let type_vars = pattern_collect(left.as_ref(), &|expr: &Expression| -> Option<String> {
            match expr {
                Expression::UnaryCommand(UnaryCommand::Named(cmd), rhs, _)
                    if cmd.as_str().eq_ignore_ascii_case("typeName") =>
                {
                    variable_name(rhs)
                }
                Expression::BinaryCommand(BinaryCommand::Named(cmd), lhs, _, _)
                    if is_type_check(cmd) =>
                {
                    variable_name(lhs)
                }
                _ => None,
            }
        });
        let note = match inner {
            Expression::Variable(bool_var_name, _)
                if !nil_vars.contains(&bool_var_name.to_lowercase())
                    && !type_vars.contains(&bool_var_name.to_lowercase()) =>
            {
                // `!isNil "z" && {z}` is guarding against z being undefined, the { } is load bearing
                "remove the { } and use the variable directly (if safe to do so)"
            }
            // a comparison of simple values cannot error, so the short circuit is not guarding it
            Expression::BinaryCommand(inner_cmd, inner_left, inner_right, _)
                if is_comparison(inner_cmd)
                    && is_simple_operand(inner_left, &nil_vars)
                    && is_simple_operand(inner_right, &nil_vars)
                    && !(errors_on_type_mismatch(inner_cmd)
                        && [inner_left, inner_right].iter().any(|operand| {
                            variable_name(operand).is_some_and(|name| type_vars.contains(&name))
                        })) =>
            {
                "remove the { } and use the comparison directly, it is cheaper than the short circuit"
            }
            _ => return Vec::new(),
        };
        vec![Arc::new(CodeS26ShortCircuitBoolVar::new(
            range.clone(),
            processed,
            config.severity(),
            note,
        ))]
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS26ShortCircuitBoolVar {
    span: Range<usize>,
    severity: Severity,
    note: &'static str,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS26ShortCircuitBoolVar {
    fn ident(&self) -> &'static str {
        "L-S26"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#short_circuit_bool_var")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        "Inefficent short circuit evaulation".to_string()
    }

    fn label_message(&self) -> String {
        "unnecessary { }".to_string()
    }

    fn note(&self) -> Option<String> {
        Some(self.note.to_string())
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}
impl CodeS26ShortCircuitBoolVar {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        processed: &Processed,
        severity: Severity,
        note: &'static str,
    ) -> Self {
        Self {
            span,
            severity,
            note,
            diagnostic: None,
        }
        .generate_processed(processed)
    }

    fn generate_processed(mut self, processed: &Processed) -> Self {
        self.diagnostic = Diagnostic::from_code_processed(&self, self.span.clone(), processed);
        self
    }
}
