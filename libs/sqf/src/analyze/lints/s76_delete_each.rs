use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, BinaryCommand, Expression, Statement, UnaryCommand};

crate::analyze::lint!(LintS76DeleteEach);

impl Lint<LintData> for LintS76DeleteEach {
    fn ident(&self) -> &'static str {
        "delete_each"
    }
    fn sort(&self) -> u32 {
        760
    }
    fn description(&self) -> &'static str {
        "Checks for deleting objects one by one, when a single command can delete all of them"
    }
    fn documentation(&self) -> &'static str {
        r"### Example

**Incorrect**
```sqf
{ deleteVehicle _x } forEach _objects;
crew _vehicle apply { _vehicle deleteVehicleCrew _x };
```
**Correct**
```sqf
deleteVehicle _objects;
deleteVehicleCrew _vehicle;
```

### Explanation

`deleteVehicle` can delete an array of objects since Arma 3 2.18, and `deleteVehicleCrew` the whole crew since 2.06.

This is only reported when the `requiredVersion` of the addon is at least that version.
"
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::help()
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
        target: &Expression,
        data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Some((command, argument)) = single_command(target, data) else {
            return Vec::new();
        };
        // the loop does more with other macros
        if does_more_with_other_macros(target, processed) {
            return Vec::new();
        }
        vec![Arc::new(CodeS76DeleteEach::new(
            target.full_span(),
            command,
            argument.source(true),
            processed,
            config.severity(),
        ))]
    }
}

/// If code was left out of the loop by an `#ifdef`
fn does_more_with_other_macros(target: &Expression, processed: &Processed) -> bool {
    let Expression::BinaryCommand(_, left, right, _) = target else {
        return false;
    };
    [left, right].into_iter().any(|side| {
        matches!(&**side, Expression::Code(code)
            if processed.left_out(code.block_span(processed)).next().is_some())
    })
}

/// The command that does the same as a whole loop, and its argument.
///
/// `None` if the addon can be used with a version of the game that doesn't have it.
pub(super) fn single_command<'a>(
    expression: &'a Expression,
    data: &LintData,
) -> Option<(&'static str, &'a Expression)> {
    let Expression::BinaryCommand(BinaryCommand::Named(name), left, right, _) = expression else {
        return None;
    };
    let (code, array) = if name.eq_ignore_ascii_case("forEach") {
        (left, right)
    } else if name.eq_ignore_ascii_case("apply") {
        (right, left)
    } else {
        return None;
    };
    let Expression::Code(code) = &**code else {
        return None;
    };
    let [Statement::Expression(delete, _)] = code.content() else {
        return None;
    };
    let (command, since, argument) = replacement(delete, array)?;
    let (required, _, _) = data.addon.as_ref()?.build_data().required_version()?;
    ((required.major(), required.minor()) >= since).then_some((command, argument))
}

/// The command that deletes all of it, the version it can do that since, and its argument
fn replacement<'a>(
    delete: &'a Expression,
    array: &'a Expression,
) -> Option<(&'static str, (u32, u32), &'a Expression)> {
    match delete {
        // deleteVehicle _x
        Expression::UnaryCommand(UnaryCommand::Named(name), object, _)
            if name.eq_ignore_ascii_case("deleteVehicle") && is_x(object) =>
        {
            Some(("deleteVehicle", (2, 18), array))
        }
        // _vehicle deleteVehicleCrew _x, for `crew _vehicle`
        Expression::BinaryCommand(BinaryCommand::Named(name), vehicle, unit, _)
            if name.eq_ignore_ascii_case("deleteVehicleCrew") && is_x(unit) =>
        {
            let Expression::UnaryCommand(UnaryCommand::Named(crew), of, _) = array else {
                return None;
            };
            let (Expression::Variable(vehicle, _), Expression::Variable(name, _)) =
                (&**vehicle, &**of)
            else {
                return None;
            };
            (crew.eq_ignore_ascii_case("crew") && vehicle.eq_ignore_ascii_case(name))
                .then_some(("deleteVehicleCrew", (2, 6), &**of))
        }
        _ => None,
    }
}

fn is_x(expression: &Expression) -> bool {
    matches!(expression, Expression::Variable(name, _) if name == "_x")
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS76DeleteEach {
    span: Range<usize>,
    command: &'static str,
    argument: String,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS76DeleteEach {
    fn ident(&self) -> &'static str {
        "L-S76"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#delete_each")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!("`{}` can delete all of them at once", self.command)
    }
    fn label_message(&self) -> String {
        "deletes one by one".to_string()
    }
    fn suggestion(&self) -> Option<String> {
        Some(format!("{} {}", self.command, self.argument))
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS76DeleteEach {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        command: &'static str,
        argument: String,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            command,
            argument,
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
