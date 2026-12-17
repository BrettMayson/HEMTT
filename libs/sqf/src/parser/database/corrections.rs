//! Corrections to the wiki data, for what the published version gets wrong.
//!
//! Every correction checks that it is still needed, so they become no-ops once
//! the wiki data is fixed and can then be removed.

use arma3_wiki::{
    Wiki,
    model::{Arg, Call, Command, OneOfValue, Param, Return, Syntax, Value},
};

/// The shape of a command that is missing from the wiki data
enum Shape {
    Nular,
    Unary,
    Binary,
}

/// Commands that exist but do nothing useful, which the wiki data leaves out.
///
/// They still have to be known, or using one is a syntax error instead of a
/// banned command (L-S09).
const BROKEN_COMMANDS: &[(&str, Shape)] = &[
    ("allSites", Shape::Nular),
    ("createSite", Shape::Binary),
    ("createTarget", Shape::Binary),
    ("debugFSM", Shape::Binary),
    ("debugLog", Shape::Unary),
    ("deleteSite", Shape::Unary),
    ("deleteTarget", Shape::Unary),
    ("echo", Shape::Unary),
    ("enemy", Shape::Nular),
    ("findCover", Shape::Binary),
    ("moveTarget", Shape::Binary),
    ("removeClothing", Shape::Binary),
    ("setHideBehind", Shape::Binary),
    ("setPosASL2", Shape::Binary),
    ("setVehicleId", Shape::Binary),
    ("textLog", Shape::Unary),
    ("textLogFormat", Shape::Unary),
];

/// Parameters that can be left out, but aren't marked as such
const OPTIONAL_PARAMS: &[(&str, &[&str])] = &[
    ("attachChild", &["miscFlags", "jointDescription"]),
    ("execFSM", &["allowTermination"]),
    ("setVariable", &["public"]),
];

/// Returns the corrected commands, to replace or add to those in the wiki
pub fn corrected_commands(wiki: &Wiki) -> Vec<Command> {
    let mut corrected: Vec<Command> = wiki
        .commands()
        .raw()
        .values()
        .filter_map(|command| {
            let mut fixed = command.clone();
            correct(&mut fixed);
            (fixed != *command).then_some(fixed)
        })
        .collect();
    corrected.extend(
        BROKEN_COMMANDS
            .iter()
            .filter(|(name, _)| wiki.commands().get(name).is_none())
            .map(|(name, shape)| broken_command(name, shape)),
    );
    corrected
}

fn correct(command: &mut Command) {
    // `diag_log` is published as `diag log`, no command has a space in its name
    if command.name().contains(' ') {
        command.set_name(command.name().replace(' ', "_"));
    }

    let name = command.name().to_lowercase();
    let optional = OPTIONAL_PARAMS
        .iter()
        .find(|(command, _)| command.eq_ignore_ascii_case(&name))
        .map_or(&[][..], |(_, params)| params);
    let mut syntaxes = command.syntax().to_vec();
    for syntax in &mut syntaxes {
        for param in [&mut syntax.left, &mut syntax.right].into_iter().flatten() {
            mark_optional(param, optional);
        }
        match name.as_str() {
            "do" => {
                if let Some(Param::Item(item)) = &mut syntax.left
                    && item.typ == Value::WhileType
                {
                    item.typ = one_of([
                        Value::WhileType,
                        Value::ForType,
                        Value::SwitchType,
                        Value::WithType,
                    ]);
                }
            }
            "addwaypoint" | "setvehicleposition" => {
                // any kind of position, or an object
                if let Some(Param::Array(elements)) = &mut syntax.right
                    && let Some(Param::Item(item)) = elements.first_mut()
                    && matches!(item.typ, Value::Position3dAGL | Value::Position3dATL)
                {
                    item.typ = one_of([Value::Position, Value::Object]);
                }
            }
            "lineintersects"
            | "lineintersectsobjs"
            | "lineintersectssurfaces"
            | "lineintersectswith" => {
                // takes `[line, line]`, described as `[[line, line]]`
                if let Some(Param::Array(outer)) = &mut syntax.right
                    && let [Param::Array(inner)] = outer.as_mut_slice()
                    && let [Param::Infinite(_)] = inner.as_slice()
                {
                    *outer = std::mem::take(inner);
                }
            }
            "setpipeffect" => {
                // some of the effects take arrays
                if let Some(Param::Array(elements)) = &mut syntax.right
                    && let Some(Param::Infinite(repeated)) = elements.last_mut()
                    && let [Param::Item(item)] = repeated.as_mut_slice()
                {
                    item.typ = Value::Anything;
                }
            }
            _ => {}
        }
    }
    if syntaxes != command.syntax() {
        command.set_syntax(syntaxes);
    }
}

fn one_of<const N: usize>(types: [Value; N]) -> Value {
    Value::OneOf(
        types
            .into_iter()
            .map(|typ| OneOfValue {
                typ,
                desc: None,
                since: None,
            })
            .collect(),
    )
}

/// Marks parameters as optional when listed, or when their description says they are
fn mark_optional(param: &mut Param, optional: &[&str]) {
    match param {
        Param::Item(item) => {
            item.optional |= optional.contains(&item.name())
                || item
                    .description()
                    .is_some_and(|desc| desc.contains("(Optional"));
        }
        Param::Array(params) | Param::Infinite(params) => {
            for param in params {
                mark_optional(param, optional);
            }
        }
    }
}

fn broken_command(name: &str, shape: &Shape) -> Command {
    let left = || Arg::Item("left".to_string());
    let right = || Arg::Item("right".to_string());
    let call = match shape {
        Shape::Nular => Call::Nular,
        Shape::Unary => Call::Unary(right()),
        Shape::Binary => Call::Binary(left(), right()),
    };
    let mut command = Command::default();
    command.set_name(name.to_string());
    command.add_group("Broken Commands".to_string());
    command.set_syntax(vec![Syntax::new(
        call,
        Return::new(Value::Anything, None),
        None,
        None,
        None,
        None,
        None,
    )]);
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::database::Database;

    #[test]
    fn underscores_are_restored() {
        let database = Database::a3(false);
        assert!(database.has_unary_command("diag_log"));
        assert!(database.has_nular_command("diag_tickTime"));
        assert!(database.wiki().commands().get("diag_log").is_some());
        assert!(
            !database
                .wiki()
                .commands()
                .raw()
                .iter()
                .any(|(key, command)| key.contains(' ') || command.name().contains(' '))
        );
    }

    #[test]
    fn broken_commands_are_known() {
        let database = Database::a3(false);
        for (name, shape) in BROKEN_COMMANDS {
            assert!(
                match shape {
                    Shape::Nular => database.has_nular_command(name),
                    Shape::Unary => database.has_unary_command(name),
                    Shape::Binary => database.has_binary_command(name),
                },
                "{name}"
            );
        }
    }

    #[test]
    fn corrections_are_not_custom_commands() {
        let database = Database::a3(false);
        assert!(!database.is_custom_command("diag_log"));
        assert!(!database.is_custom_command("setVariable"));
    }

    #[test]
    fn nothing_left_to_correct() {
        let database = Database::a3(false);
        let left: Vec<_> = corrected_commands(database.wiki())
            .iter()
            .map(|c| c.name().to_string())
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }
}
