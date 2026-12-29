use std::{collections::HashSet, ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{BinaryCommand, Expression, Statement, Statements, UnaryCommand, analyze::LintData};

crate::analyze::lint!(LintS78NetworkInLoop);

impl Lint<LintData> for LintS78NetworkInLoop {
    fn ident(&self) -> &'static str {
        "network_in_loop"
    }
    fn sort(&self) -> u32 {
        780
    }
    fn description(&self) -> &'static str {
        "Checks for code that sends more over the network than it has to"
    }
    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
{
    GVAR(score) = GVAR(score) + (_x getVariable ["score", 0]);
    publicVariable QGVAR(score);
} forEach allPlayers;

{ "Hello" remoteExec ["hint", _x] } forEach allPlayers;

addMissionEventHandler ["EachFrame", {
    player setVariable ["looking", getCameraViewDirection player, true];
}];
```

**Correct**
```sqf
{
    GVAR(score) = GVAR(score) + (_x getVariable ["score", 0]);
} forEach allPlayers;
publicVariable QGVAR(score);

"Hello" remoteExec ["hint", allPlayers];

// a few times per second is enough
[{
    player setVariable ["looking", getCameraViewDirection player, true];
}, 0.2] call CBA_fnc_addPerFrameHandler;
```

### Explanation

Everything that is sent to all players takes bandwidth from the whole server, and the machine that sends it can have 60 frames per second or more. These are reported:

- `publicVariable`, a public `setVariable`, `remoteExec` or a CBA event in code that runs every frame
- The same variable made public in every pass of a `forEach`, `apply` or `for`, when only the last value stays
- The same `remoteExec` for every `_x`, as it also takes an array of targets

Only what always runs is checked. Nothing is reported after an `exitWith` or in an `if`, as that could limit how often it is sent.
"#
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
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let mut found = Vec::new();
        if let Some(code) = every_frame(target) {
            unconditional(code, &mut |send| {
                found.push((Reason::EveryFrame, send.command, send.span.clone()));
            });
        }
        if let Some((code, variable)) = loop_body(target) {
            let mut inside: HashSet<String> = ["_x", "_y", "_foreachindex"]
                .iter()
                .map(ToString::to_string)
                .chain(variable.map(str::to_lowercase))
                .collect();
            let mut waits = false;
            for statement in code.walk_statements() {
                if let Statement::AssignLocal(name, _, _) | Statement::AssignGlobal(name, _, _) =
                    statement
                {
                    inside.insert(name.to_lowercase());
                }
            }
            for expression in code.walk_expressions() {
                match expression {
                    Expression::UnaryCommand(UnaryCommand::Named(name), argument, _) => {
                        let name = name.to_ascii_lowercase();
                        waits |= ["sleep", "uisleep", "waituntil"].contains(&name.as_str());
                        if name == "params" || name == "private" {
                            inside.extend(strings(argument));
                        }
                    }
                    Expression::BinaryCommand(BinaryCommand::Named(name), _, argument, _)
                        if name.eq_ignore_ascii_case("params") =>
                    {
                        inside.extend(strings(argument));
                    }
                    _ => {}
                }
            }
            if !waits {
                unconditional(code, &mut |send| {
                    if let Some(reason) = send.repeats(&inside) {
                        found.push((reason, send.command, send.span.clone()));
                    }
                });
            }
        }
        found
            .into_iter()
            .map(|(reason, command, span)| {
                Arc::new(CodeS78NetworkInLoop::new(
                    span,
                    reason,
                    command.to_string(),
                    processed,
                    config.severity(),
                )) as Arc<dyn Code>
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    EveryFrame,
    SameVariable,
    SameForEveryTarget,
}

/// Something that is sent to other machines
struct Send<'a> {
    command: &'a str,
    /// The object of `setVariable`, or the arguments of `remoteExec`
    left: Option<&'a Expression>,
    right: &'a Expression,
    span: &'a Range<usize>,
}

impl Send<'_> {
    /// If the same is sent in every pass of a loop that sets these variables
    fn repeats(&self, inside: &HashSet<String>) -> Option<Reason> {
        let constant = |expression: &Expression| {
            !expression.walk_expressions().iter().any(|part| match part {
                Expression::Variable(name, _) => inside.contains(&name.to_lowercase()),
                // could be something else every time
                Expression::Code(_) => true,
                _ => false,
            })
        };
        let elements = match self.right {
            Expression::Array(elements, _) => elements.as_slice(),
            _ => &[],
        };
        match self.command.to_ascii_lowercase().as_str() {
            "publicvariable" | "publicvariableserver"
                if matches!(self.right, Expression::String(..)) =>
            {
                Some(Reason::SameVariable)
            }
            // what it is set on has to be something simple, `createVehicle` is another every time
            "setvariable"
                if matches!(
                    self.left,
                    Some(Expression::Variable(..) | Expression::NularCommand(..))
                ) && self.left.is_some_and(constant)
                    && matches!(elements.first(), Some(Expression::String(..))) =>
            {
                Some(Reason::SameVariable)
            }
            "remoteexec" | "remoteexeccall"
                if matches!(elements.get(1), Some(Expression::Variable(target, _)) if target.eq_ignore_ascii_case("_x"))
                    && matches!(elements.first(), Some(Expression::String(..)))
                    && self.left.is_none_or(constant) =>
            {
                Some(Reason::SameForEveryTarget)
            }
            _ => None,
        }
    }
}

/// The code of something that runs it every frame
fn every_frame(expression: &Expression) -> Option<&Statements> {
    let (arguments, code) = match expression {
        Expression::UnaryCommand(UnaryCommand::Named(command), code, _)
            if command.eq_ignore_ascii_case("onEachFrame") =>
        {
            let Expression::Code(code) = &**code else {
                return None;
            };
            return Some(code);
        }
        Expression::UnaryCommand(UnaryCommand::Named(command), arguments, _)
        | Expression::BinaryCommand(BinaryCommand::Named(command), _, arguments, _)
            if ["addmissioneventhandler", "ctrladdeventhandler"]
                .contains(&command.to_ascii_lowercase().as_str()) =>
        {
            let Expression::Array(arguments, _) = &**arguments else {
                return None;
            };
            let Expression::String(event, _, _) = arguments.first()? else {
                return None;
            };
            if !["eachframe", "draw3d", "draw"].contains(&event.to_ascii_lowercase().as_str()) {
                return None;
            }
            (arguments, 1)
        }
        Expression::BinaryCommand(BinaryCommand::Named(command), arguments, function, _)
            if command.eq_ignore_ascii_case("call") =>
        {
            let (Expression::Array(arguments, _), Expression::Variable(function, _)) =
                (&**arguments, &**function)
            else {
                return None;
            };
            if !function.eq_ignore_ascii_case("CBA_fnc_addPerFrameHandler") {
                return None;
            }
            match arguments.get(1) {
                None => {}
                Some(Expression::Number(delay, _)) if delay.0 <= 0.0 => {}
                Some(_) => return None,
            }
            (arguments, 0)
        }
        _ => return None,
    };
    match arguments.get(code)? {
        Expression::Code(code) => Some(code),
        _ => None,
    }
}

/// The body of a loop that runs at once, and the variable of a `for`
fn loop_body(expression: &Expression) -> Option<(&Statements, Option<&str>)> {
    let Expression::BinaryCommand(BinaryCommand::Named(command), left, right, _) = expression
    else {
        return None;
    };
    let (code, variable) = match command.to_ascii_lowercase().as_str() {
        "foreach" | "foreachreversed" => (left, None),
        "apply" => (right, None),
        "do" => {
            let variable = left
                .walk_expressions()
                .into_iter()
                .find_map(|part| match part {
                    Expression::UnaryCommand(UnaryCommand::Named(command), variable, _)
                        if command.eq_ignore_ascii_case("for") =>
                    {
                        match &**variable {
                            Expression::String(variable, _, _) => Some(&**variable),
                            _ => None,
                        }
                    }
                    _ => None,
                });
            (right, Some(variable?))
        }
        _ => return None,
    };
    match &**code {
        Expression::Code(code) => Some((code, variable)),
        _ => None,
    }
}

fn strings(expression: &Expression) -> Vec<String> {
    expression
        .walk_expressions()
        .into_iter()
        .filter_map(|part| match part {
            Expression::String(content, _, _) => Some(content.to_lowercase()),
            _ => None,
        })
        .collect()
}

/// Find what is always sent, and not only if some condition is met
///
/// Returns false if the rest of the code may not run
fn unconditional<'a>(statements: &'a Statements, found: &mut impl FnMut(Send<'a>)) -> bool {
    statements.content().iter().all(|statement| {
        let (Statement::AssignGlobal(_, expression, _)
        | Statement::AssignLocal(_, expression, _)
        | Statement::Expression(expression, _)) = statement;
        unconditional_expression(expression, found)
    })
}

fn unconditional_expression<'a>(
    expression: &'a Expression,
    found: &mut impl FnMut(Send<'a>),
) -> bool {
    let (command, left, right, span) = match expression {
        Expression::UnaryCommand(UnaryCommand::Named(command), right, span) => {
            (command.as_str(), None, &**right, span)
        }
        Expression::BinaryCommand(BinaryCommand::Named(command), left, right, span) => {
            (command.as_str(), Some(&**left), &**right, span)
        }
        _ => return true,
    };
    let name = command.to_ascii_lowercase();
    let sent = match name.as_str() {
        "publicvariable"
        | "publicvariableserver"
        | "publicvariableclient"
        | "remoteexec"
        | "remoteexeccall" => Some(command),
        "setvariable" => match right {
            Expression::Array(elements, _)
                if matches!(
                    elements.get(2),
                    Some(
                        Expression::Boolean(true, _)
                            | Expression::Number(..)
                            | Expression::Array(..)
                    )
                ) =>
            {
                Some(command)
            }
            _ => None,
        },
        "call" => match right {
            Expression::Code(code) => return unconditional(code, found),
            Expression::Variable(function, _)
                if [
                    "cba_fnc_globalevent",
                    "cba_fnc_globaleventjip",
                    "cba_fnc_serverevent",
                    "cba_fnc_targetevent",
                ]
                .contains(&function.to_ascii_lowercase().as_str()) =>
            {
                Some(function.as_str())
            }
            _ => None,
        },
        "exitwith" | "breakout" | "breakwith" | "continuewith" | "breakto" => return false,
        _ => None,
    };
    if let Some(command) = sent {
        found(Send {
            command,
            left,
            right,
            span,
        });
    }
    true
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS78NetworkInLoop {
    span: Range<usize>,
    reason: Reason,
    command: String,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS78NetworkInLoop {
    fn ident(&self) -> &'static str {
        "L-S78"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#network_in_loop")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        match self.reason {
            Reason::EveryFrame => {
                format!("`{}` is sent over the network every frame", self.command)
            }
            Reason::SameVariable => format!(
                "`{}` sends the same variable in every pass of the loop",
                self.command
            ),
            Reason::SameForEveryTarget => {
                format!("`{}` is sent to one target at a time", self.command)
            }
        }
    }
    fn label_message(&self) -> String {
        match self.reason {
            Reason::EveryFrame => "runs every frame",
            Reason::SameVariable => "only the last one is needed",
            Reason::SameForEveryTarget => "the same for every target",
        }
        .to_string()
    }
    fn help(&self) -> Option<String> {
        Some(
            match self.reason {
                Reason::EveryFrame => {
                    "only send it when it changes, or a few times per second at most"
                }
                Reason::SameVariable => "send it once after the loop",
                Reason::SameForEveryTarget => "use the array as the target, without the loop",
            }
            .to_string(),
        )
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS78NetworkInLoop {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        reason: Reason,
        command: String,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            reason,
            command,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeS78NetworkInLoop);
