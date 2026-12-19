//! Reads `CfgRemoteExec`

use hemtt_workspace::remote_exec::{AllowList, RemoteExecRules};

use crate::{Class, Config, Number, Property, Value};

#[must_use]
/// The rules in `CfgRemoteExec`, if the config has it
///
/// `None` if any of it is inherited, as that can be from another config
pub fn rules(config: &Config) -> Option<RemoteExecRules> {
    let root = class(&config.0, "CfgRemoteExec")?;
    let list = |name: &str| {
        let exists = root.iter().any(|property| {
            matches!(property, Property::Class(class) if class
                .name()
                .is_some_and(|ident| ident.as_str().eq_ignore_ascii_case(name)))
        });
        if exists {
            Some(allow_list(class(root, name)?))
        } else {
            Some(AllowList::default())
        }
    };
    Some(RemoteExecRules {
        functions: list("Functions")?,
        commands: list("Commands")?,
    })
}

fn allow_list(properties: &[Property]) -> AllowList {
    AllowList {
        mode: number(properties, "mode"),
        allowed: properties
            .iter()
            .filter_map(|property| match property {
                Property::Class(Class::Local {
                    name, properties, ..
                }) => Some((
                    name.as_str().to_lowercase(),
                    number(properties, "allowedTargets").unwrap_or_default(),
                )),
                _ => None,
            })
            .collect(),
    }
}

/// The content of a class that doesn't inherit
fn class<'a>(properties: &'a [Property], name: &str) -> Option<&'a [Property]> {
    properties.iter().find_map(|property| match property {
        Property::Class(Class::Local {
            name: ident,
            parent: None,
            properties,
            ..
        }) if ident.as_str().eq_ignore_ascii_case(name) => Some(properties.as_slice()),
        _ => None,
    })
}

fn number(properties: &[Property], key: &str) -> Option<i32> {
    properties.iter().find_map(|property| match property {
        Property::Entry {
            name,
            value: Value::Number(Number::Int32 { value, .. }),
            ..
        } if name.as_str().eq_ignore_ascii_case(key) => Some(*value),
        _ => None,
    })
}
