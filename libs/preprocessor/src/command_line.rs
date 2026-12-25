//! Macros that are given on the command line

use hemtt_common::config::MacroDefinition;
use pest::Parser;

use crate::{
    defines::Defines,
    parse::{PreprocessorParser, Rule},
};

/// Read a macro to define, `NAME` or `NAME=VALUE`
///
/// # Errors
/// If a source file could not define it, with a message for the user
pub fn define(arg: &str) -> Result<MacroDefinition, String> {
    let (name, value) = arg
        .split_once('=')
        .map_or((arg, None), |(name, value)| (name, Some(value)));
    check_name(name)?;
    // How the game was started decides if the runtime macros are defined
    if Defines::is_builtin(name) && !Defines::is_runtime(name) {
        return Err(format!("`{name}` is a built-in macro, it can't be changed"));
    }
    if let Some(value) = value {
        if value.contains(['\n', '\r']) {
            return Err(String::from("the value can't have more than one line"));
        }
        if PreprocessorParser::parse(Rule::file, value).is_err() {
            return Err(String::from(
                "the value has a character that is not supported",
            ));
        }
    }
    Ok(MacroDefinition {
        name: name.to_string(),
        value: value.map(String::from),
    })
}

/// Read the name of a macro to undefine
///
/// # Errors
/// If it is not a name, or a macro that can't be undefined, with a message for the user
pub fn undefine(arg: &str) -> Result<String, String> {
    check_name(arg)?;
    if !Defines::can_undefine(arg) {
        return Err(format!(
            "`{arg}` is a built-in macro, it can't be undefined"
        ));
    }
    Ok(arg.to_string())
}

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err(String::from("the name of the macro is missing"));
    }
    if name.starts_with(|c: char| c.is_ascii_digit())
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(format!(
            "`{name}` is not a macro name, it can only have letters, digits and `_`, and can't start with a digit"
        ));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{define, undefine};

    #[test]
    fn define_values() {
        for (arg, name, value) in [
            ("A", "A", None),
            ("_a1=1", "_a1", Some("1")),
            ("A=", "A", Some("")),
            ("A=b = \"c d\"", "A", Some("b = \"c d\"")),
            ("__A3_DEBUG__=1", "__A3_DEBUG__", Some("1")),
        ] {
            let definition = define(arg).unwrap();
            assert_eq!(definition.name, name);
            assert_eq!(definition.value.as_deref(), value);
        }
    }

    #[test]
    fn invalid() {
        for arg in [
            "", "=1", "1A", "A-B", "A B=1", "A(x)=x", "Ä", "A=1\n2", "A=\u{7}",
        ] {
            assert!(define(arg).is_err(), "{arg}");
        }
        for arg in ["", "1A", "A=1", "A(x)"] {
            assert!(undefine(arg).is_err(), "{arg}");
        }
    }

    #[test]
    fn builtins() {
        for name in ["__FILE__", "__ARMA3__", "__EVAL", "__GAME_BUILD__"] {
            assert!(define(name).unwrap_err().contains("built-in"), "{name}");
        }
        for name in ["__FILE__", "__ARMA3__", "__A3_DEBUG__"] {
            assert_eq!(undefine(name).unwrap(), name);
        }
        for name in ["__EVAL", "__GAME_BUILD__"] {
            assert!(undefine(name).is_err(), "{name}");
        }
    }
}
