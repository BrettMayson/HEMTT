use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Label, Processed, Severity},
};

use crate::{
    BinaryCommand, Expression, NularCommand, Statement, Statements, UnaryCommand, analyze::LintData,
};

crate::analyze::lint!(LintS66UnreachableCode);

impl Lint<LintData> for LintS66UnreachableCode {
    fn ident(&self) -> &'static str {
        "unreachable_code"
    }
    fn sort(&self) -> u32 {
        660
    }
    fn description(&self) -> &'static str {
        "Checks for code after a command that always leaves the scope"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
private _fnc_check = {
    throw "not implemented";
    hint "never shown";
};
{
    continue;
    deleteVehicle _x; // never runs
} forEach _vehicles;
```

### Explanation

Nothing after `throw`, `break`, `breakWith`, `breakOut`, `breakTo`, `continue` or `continueWith` runs in the same scope. This also applies to `if (true) exitWith {}`, which is sometimes left behind after testing.

Code is also reached when what leaves the scope is only there because of an `#if`, `#ifdef` or `#ifndef` that the code is not in, or when the condition is a macro. With other macros it does run.

```sqf
#ifndef MYPROJECT_PERFORMANCE_COUNTERS
if (true) exitWith { hint "counters are not enabled" };
#endif
hint "not reported";
```

The game ignores `break` and `continue` when there is no loop, and `breakTo` with the name of the scope it is already in. The code after these does run, so they are not reported. A function can also be called from a loop, so only loops in the same file are considered.
"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }
    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner), Box::new(LoopRunner)]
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
        report(
            target,
            |before, last| leaves_scope(before, last, processed),
            processed,
            config,
        )
        .into_iter()
        .collect()
    }
}

/// `break` and `continue` only do something in a loop
struct LoopRunner;
impl LintRunner<LintData> for LoopRunner {
    type Target = Expression;
    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Expression,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Some(body) = loop_body(target) else {
            return Vec::new();
        };
        let mut blocks = vec![body];
        let mut codes = Vec::new();
        while let Some(block) = blocks.pop() {
            codes.extend(report(
                block,
                |_, last| leaves_loop(last),
                processed,
                config,
            ));
            for statement in block.content() {
                let (Statement::Expression(expression, _)
                | Statement::AssignLocal(_, expression, _)
                | Statement::AssignGlobal(_, expression, _)) = statement;
                blocks_in(expression, &mut blocks);
            }
        }
        codes
    }
}

/// Report what is after the first statement that leaves.
///
/// Unless that is only sometimes there, because of an `#ifdef` that what is after it is not in.
///
/// `leaves` gets the statements before it, and the statement.
fn report(
    target: &Statements,
    leaves: impl Fn(&[Statement], &Statement) -> Option<&'static str>,
    processed: &Processed,
    config: &LintConfig,
) -> Option<Arc<dyn Code>> {
    let content = target.content();
    let (index, next, command) = content.windows(2).enumerate().find_map(|(index, pair)| {
        let [statement, next] = pair else {
            return None;
        };
        let command = leaves(&content[..index], statement)?;
        processed
            .is_there_with(statement.span().start, next.span().start)
            .then_some((index, next, command))
    })?;
    let to = processed
        .branch_end(content[index].span().start)
        .unwrap_or(usize::MAX)
        .min(target.span().end);
    let span = match next {
        Statement::Expression(expression, _) => expression.full_span(),
        _ => next.span().clone(),
    };
    Some(Arc::new(CodeS66UnreachableCode::new(
        span,
        unreachable(processed, content[index].span().end, to),
        command,
        processed,
        config.severity(),
    )))
}

/// The code that a loop repeats
fn loop_body(expression: &Expression) -> Option<&Statements> {
    let body = match expression {
        Expression::UnaryCommand(UnaryCommand::Named(name), body, _) => {
            find(name, &["while", "waitUntil"])?;
            body
        }
        Expression::BinaryCommand(BinaryCommand::Named(name), lhs, rhs, _) => {
            match find(
                name,
                &["forEach", "count", "apply", "select", "findIf", "do"],
            )? {
                "forEach" | "count" => lhs,
                // `switch` and `with` also have a `do`
                "do" if !is_loop(lhs) => return None,
                _ => rhs,
            }
        }
        _ => return None,
    };
    match &**body {
        Expression::Code(body) => Some(body),
        _ => None,
    }
}

/// If what is before a `do` is a `while` or `for`
fn is_loop(expression: &Expression) -> bool {
    match expression {
        Expression::UnaryCommand(UnaryCommand::Named(name), _, _) => {
            find(name, &["while", "for"]).is_some()
        }
        // for "_i" from 0 to 1
        Expression::BinaryCommand(_, lhs, _, _) => is_loop(lhs),
        _ => false,
    }
}

/// The code in an expression that runs as a part of the loop around it.
///
/// Not the code of loops in it, or code that can run somewhere else.
fn blocks_in<'a>(expression: &'a Expression, blocks: &mut Vec<&'a Statements>) {
    let (operands, runs) = match expression {
        Expression::UnaryCommand(command, operand, _) => (
            vec![&**operand],
            matches!(command, UnaryCommand::Named(name) if find(name, &["call", "default", "try"]).is_some()),
        ),
        Expression::BinaryCommand(command, lhs, rhs, _) => (
            vec![&**lhs, &**rhs],
            match command {
                BinaryCommand::Else | BinaryCommand::Associate => true,
                BinaryCommand::Named(name) => match find(name, &["then", "call", "do"]) {
                    Some("do") => is_switch(lhs),
                    command => command.is_some(),
                },
                _ => false,
            },
        ),
        _ => return,
    };
    for operand in operands {
        match operand {
            Expression::Code(code) if runs => blocks.push(code),
            Expression::Code(_) => {}
            operand => blocks_in(operand, blocks),
        }
    }
}

fn is_switch(expression: &Expression) -> bool {
    matches!(expression, Expression::UnaryCommand(UnaryCommand::Named(name), _, _) if name.eq_ignore_ascii_case("switch"))
}

/// The command that leaves this pass of the loop, or all of it
fn leaves_loop(statement: &Statement) -> Option<&'static str> {
    match statement {
        Statement::Expression(Expression::NularCommand(NularCommand { name }, _), _) => {
            find(name, &["break", "continue"])
        }
        Statement::Expression(Expression::UnaryCommand(UnaryCommand::Named(name), _, _), _) => {
            find(name, &["breakWith", "continueWith"])
        }
        _ => None,
    }
}

/// All the code from after the command that leaves to the end of the block, for editors to fade out.
///
/// `None` if it isn't written in one place, like when a macro expands to a part of it.
fn unreachable(processed: &Processed, from: usize, to: usize) -> Option<Label> {
    let code = processed.extract(&(from..to));
    // what is left of the statement that leaves
    let rest = code.split_once(';')?.1;
    let start = to - rest.trim_start().chars().count();
    let end = start + rest.trim().chars().count();
    if start == end {
        return None;
    }
    let first = processed.mapping(start)?;
    let last = processed.mapping(end - 1)?;
    let range = first.original_start()..last.original_end();
    if first.source() != last.source() || range.is_empty() {
        return None;
    }
    let (file, _) = processed.source(first.source())?;
    Some(Label::primary(file.clone(), range))
}

/// The command that always leaves the scope the statement is in
fn leaves_scope(
    before: &[Statement],
    statement: &Statement,
    processed: &Processed,
) -> Option<&'static str> {
    let Statement::Expression(expression, _) = statement else {
        return None;
    };
    match expression {
        Expression::UnaryCommand(UnaryCommand::Named(name), argument, _) => {
            let command = find(name, &["throw", "breakOut", "breakTo"])?;
            (command != "breakTo" || leaves_to(before, argument)).then_some(command)
        }
        Expression::BinaryCommand(BinaryCommand::Named(name), lhs, _, _) => {
            if name.eq_ignore_ascii_case("breakOut") {
                return Some("breakOut");
            }
            if name.eq_ignore_ascii_case("exitWith")
                && let Expression::UnaryCommand(UnaryCommand::Named(command), condition, span) =
                    &**lhs
                && command.eq_ignore_ascii_case("if")
                && let Expression::Boolean(true, value) = &**condition
                && !is_macro_in(processed, value.start, span.start)
            {
                return Some("if (true) exitWith");
            }
            None
        }
        _ => None,
    }
}

/// If a value is from a macro that the command using it is not in, it can be something else then
fn is_macro_in(processed: &Processed, value: usize, command: usize) -> bool {
    let from = |offset| {
        processed
            .mapping(offset)
            .filter(|mapping| mapping.was_macro())
            .map(|mapping| (mapping.source(), mapping.original_start()))
    };
    from(value).is_some_and(|value| from(command) != Some(value))
}

/// If `breakTo` goes to another scope, it does nothing with the name of the one it is in
fn leaves_to(before: &[Statement], scope: &Expression) -> bool {
    let Expression::String(scope, _, _) = scope else {
        return false;
    };
    !before.iter().any(|statement| {
        let Statement::Expression(Expression::UnaryCommand(UnaryCommand::Named(name), own, _), _) =
            statement
        else {
            return false;
        };
        name.eq_ignore_ascii_case("scopeName")
            && !matches!(&**own, Expression::String(own, _, _) if !own.eq_ignore_ascii_case(scope))
    })
}

fn find(name: &str, commands: &[&'static str]) -> Option<&'static str> {
    commands
        .iter()
        .copied()
        .find(|command| command.eq_ignore_ascii_case(name))
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS66UnreachableCode {
    span: Range<usize>,
    unreachable: Option<Label>,
    command: &'static str,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS66UnreachableCode {
    fn ident(&self) -> &'static str {
        "L-S66"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#unreachable_code")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        "code is never reached".to_string()
    }
    fn label_message(&self) -> String {
        "never runs".to_string()
    }
    fn note(&self) -> Option<String> {
        Some(format!(
            "`{}` always leaves the scope before this",
            self.command
        ))
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS66UnreachableCode {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        unreachable: Option<Label>,
        command: &'static str,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            unreachable,
            command,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
    fn generate_processed(mut self, processed: &Processed) -> Self {
        let diagnostic = Diagnostic::from_code_processed(&self, self.span.clone(), processed);
        self.diagnostic = match self.unreachable.take() {
            Some(label) => diagnostic.map(|diagnostic| diagnostic.with_unnecessary(label)),
            None => diagnostic,
        };
        self
    }
}
