use std::{ops::Range, sync::Arc};

use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{
    BinaryCommand, Expression, Statement, UnaryCommand,
    analyze::{LintData, pattern_collect},
};

crate::analyze::lint!(LintS26ShortCircuitBoolVar);

impl Lint<LintData> for LintS26ShortCircuitBoolVar {
    fn ident(&self) -> &'static str {
        "short_circuit_bool_var"
    }

    fn sort(&self) -> u32 {
        260
    }

    fn description(&self) -> &'static str {
        "Checks for inefficient short circuit evaluation"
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
if (_x isEqualType 0 && {_x > 5}) then { }; // not reported
```

`isEqualTo` and `isNotEqualTo` accept any type and never error, so they are suggested in place of
both the type check and the `==` or `!=`:
```sqf
if (_x isEqualType "" && {_x != ""}) then { }; // reported
if (_x isNotEqualTo "") then { }; // better
```
`_x isNotEqualTo ""` is also true when `_x` is not a string. Keep the type check if other types
have to be excluded.

They are case-sensitive, so this is not suggested for strings that contain letters, or when both
sides are variables:
```sqf
if (_x isEqualType "" && {_x == "abc"}) then { }; // not reported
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

/// The command that gives the same result as `==` or `!=` without erroring on different types.
///
/// `isEqualTo` and `isNotEqualTo` are case-sensitive, so one side must be a literal without letters.
fn type_safe_equivalent(
    cmd: &BinaryCommand,
    left: &Expression,
    right: &Expression,
) -> Option<&'static str> {
    let caseless = |expr: &Expression| match expr {
        Expression::Number(..) | Expression::Boolean(..) => true,
        Expression::String(string, _, _) => !string.chars().any(char::is_alphabetic),
        _ => false,
    };
    if !caseless(left) && !caseless(right) {
        return None;
    }
    match cmd {
        BinaryCommand::Eq => Some("isEqualTo"),
        BinaryCommand::NotEq => Some("isNotEqualTo"),
        _ => None,
    }
}

/// Extend the span of a code block's content to include its `{` and `}`
fn span_with_braces(source: &[char], span: &Range<usize>) -> Option<Range<usize>> {
    let start = source
        .get(..span.start)?
        .iter()
        .rposition(|c| !c.is_whitespace())?;
    let end = span.end
        + source
            .get(span.end..)?
            .iter()
            .position(|c| !c.is_whitespace() && *c != ';')?;
    (source[start] == '{' && source[end] == '}').then(|| start..end + 1)
}

/// The type check that directly guards the short circuit, when a comparison that accepts any type
/// can replace both of them
fn replaceable_type_check<'a>(
    cmd: &BinaryCommand,
    left: &'a Expression,
    guarded: &str,
    replacement: &str,
) -> Option<&'a Expression> {
    // `a && check && {..}`, the check is the last part of the left side
    let mut check = left;
    while let Expression::BinaryCommand(left_cmd, _, last, _) = check
        && left_cmd == cmd
    {
        check = last;
    }
    let mut inner = check;
    let mut negated = false;
    while let Expression::UnaryCommand(UnaryCommand::Not, child, _) = inner {
        negated = !negated;
        inner = child;
    }
    let checks_variable = match inner {
        Expression::BinaryCommand(BinaryCommand::Named(name), var, _, _) => {
            name.eq_ignore_ascii_case("isEqualType")
                && variable_name(var).as_deref() == Some(guarded)
        }
        Expression::BinaryCommand(
            type_cmd @ (BinaryCommand::Eq | BinaryCommand::NotEq),
            type_name,
            expected,
            _,
        ) => {
            negated ^= matches!(type_cmd, BinaryCommand::NotEq);
            matches!(**expected, Expression::String(..))
                && matches!(&**type_name, Expression::UnaryCommand(UnaryCommand::Named(name), var, _)
                    if name.eq_ignore_ascii_case("typeName")
                        && variable_name(var).as_deref() == Some(guarded))
        }
        _ => false,
    };
    let replaceable = match cmd {
        // a value of another type makes this false, or true for `isNotEqualTo`, where the check
        // is there to avoid the error
        BinaryCommand::And => !negated,
        // a value of another type makes this true, `isEqualTo` would be false
        BinaryCommand::Or => negated && replacement == "isNotEqualTo",
        _ => false,
    };
    (checks_variable && replaceable).then_some(check)
}

/// The span from the start of the type check to the end of the block, including the parentheses
/// around the type check
fn span_with_check(source: &[char], check: usize, block: &Range<usize>) -> Option<Range<usize>> {
    let mut start = check;
    let mut depth = 0i32;
    let mut unopened = 0i32;
    let mut quote = None;
    for c in source.get(check..block.start)? {
        if let Some(open) = quote {
            if open == *c {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(*c),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                unopened = unopened.max(-depth);
            }
            _ => {}
        }
    }
    if depth + unopened != 0 {
        return None;
    }
    for _ in 0..unopened {
        start = source[..start].iter().rposition(|c| !c.is_whitespace())?;
        if source[start] != '(' {
            return None;
        }
    }
    Some(start..block.end)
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
        Expression::Variable(var_name, _) => !nil_vars.contains(&var_name.to_lowercase()),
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
        let Expression::Code(statements) = &**right else {
            return Vec::new();
        };
        if statements.content().len() != 1 {
            return Vec::new();
        }
        let Statement::Expression(ref inner, ref range) = statements.content()[0] else {
            return Vec::new();
        };
        let nil_vars = pattern_collect(left.as_ref(), &|expr: &Expression| -> Option<String> {
            if let Expression::UnaryCommand(UnaryCommand::Named(cmd), nil_rhs, _) = expr
                && cmd.as_str().eq_ignore_ascii_case("isNil")
                && let Expression::String(isnil_input_str, _, _) = nil_rhs.as_ref()
            {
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
        let is_type_guarded =
            |expr: &Expression| variable_name(expr).is_some_and(|name| type_vars.contains(&name));
        let mut span = range.clone();
        let mut suggestion = None;
        let mut replaces_check = false;
        let note = match inner {
            Expression::Variable(bool_var_name, _)
                if !nil_vars.contains(&bool_var_name.to_lowercase()) && !is_type_guarded(inner) =>
            {
                // `!isNil "z" && {z}` is guarding against z being undefined, the { } is load bearing
                "remove the { } and use the variable directly (if safe to do so)"
            }
            // a comparison of simple values cannot error, so the short circuit is not guarding it
            Expression::BinaryCommand(inner_cmd, inner_left, inner_right, _)
                if is_comparison(inner_cmd)
                    && is_simple_operand(inner_left, &nil_vars)
                    && is_simple_operand(inner_right, &nil_vars) =>
            {
                if errors_on_type_mismatch(inner_cmd)
                    && (is_type_guarded(inner_left) || is_type_guarded(inner_right))
                {
                    let Some(command) = type_safe_equivalent(inner_cmd, inner_left, inner_right)
                    else {
                        return Vec::new();
                    };
                    // the suggestion replaces the whole block, so the span has to cover the { },
                    // and the type check when that isn't needed either
                    let source = processed.as_str().chars().collect::<Vec<_>>();
                    if let Some(block) = span_with_braces(&source, range) {
                        let guarded = if is_type_guarded(inner_left) {
                            inner_left
                        } else {
                            inner_right
                        };
                        let with_check = variable_name(guarded)
                            .and_then(|name| replaceable_type_check(cmd, left, &name, command))
                            .and_then(|check| {
                                span_with_check(&source, check.full_span().start, &block)
                            });
                        replaces_check = with_check.is_some();
                        span = with_check.unwrap_or(block);
                        suggestion = Some(format!(
                            "{} {command} {}",
                            inner_left.source(true),
                            inner_right.source(true)
                        ));
                    }
                    match (command, replaces_check) {
                        ("isEqualTo", true) => {
                            "`isEqualTo` accepts any type, so the type check is not needed"
                        }
                        ("isEqualTo", false) => {
                            "`isEqualTo` accepts any type, so the { } is not needed"
                        }
                        (_, true) => {
                            "`isNotEqualTo` accepts any type, so the type check is not needed"
                        }
                        (_, false) => "`isNotEqualTo` accepts any type, so the { } is not needed",
                    }
                } else {
                    "remove the { } and use the comparison directly, it is cheaper than the short circuit"
                }
            }
            _ => return Vec::new(),
        };
        vec![Arc::new(CodeS26ShortCircuitBoolVar::new(
            span,
            processed,
            config.severity(),
            note,
            suggestion,
            replaces_check,
        ))]
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS26ShortCircuitBoolVar {
    span: Range<usize>,
    severity: Severity,
    note: &'static str,
    suggestion: Option<String>,
    /// The span also covers the type check in front of the block
    replaces_check: bool,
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
        "inefficient short circuit evaluation".to_string()
    }

    fn label_message(&self) -> String {
        if self.replaces_check {
            "unnecessary type check and { }".to_string()
        } else {
            "unnecessary { }".to_string()
        }
    }

    fn note(&self) -> Option<String> {
        Some(self.note.to_string())
    }

    fn suggestion(&self) -> Option<String> {
        self.suggestion.clone()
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
        suggestion: Option<String>,
        replaces_check: bool,
    ) -> Self {
        Self {
            span,
            severity,
            note,
            suggestion,
            replaces_check,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeS26ShortCircuitBoolVar);
