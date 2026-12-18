#![allow(clippy::unwrap_used)]

use hemtt_config::{Class, Config, Item, Property, Value};
use hemtt_preprocessor::Processor;
use hemtt_workspace::LayerType;

fn config() -> Config {
    let workspace = hemtt_workspace::Workspace::builder()
        .physical(
            &std::path::PathBuf::from("tests/auto_add"),
            LayerType::Source,
        )
        .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
        .unwrap();
    let source = workspace.join("source.hpp").unwrap();
    let processed = Processor::run(
        &source,
        &hemtt_common::config::PreprocessorOptions::default(),
    )
    .unwrap();
    hemtt_config::parse(None, &processed).unwrap().into_config()
}

fn array(config: &Config, name: &str) -> Vec<String> {
    let Some(Property::Class(Class::Local { properties, .. })) = config
        .to_class()
        .properties()
        .iter()
        .find(|p| p.name().as_str() == "CfgPatches")
        .cloned()
    else {
        panic!("no CfgPatches");
    };
    let Some(Property::Class(Class::Local { properties, .. })) = properties.first() else {
        panic!("no patch");
    };
    let Some(Property::Entry {
        value: Value::Array(array),
        ..
    }) = properties.iter().find(|p| p.name().as_str() == name)
    else {
        panic!("no {name}");
    };
    array
        .items()
        .iter()
        .map(|item| match item {
            Item::Str(s) => s.value().to_string(),
            _ => panic!("not a string"),
        })
        .collect()
}

#[test]
fn listed_classes_are_not_added_again() {
    let mut config = config();
    assert_eq!(config.auto_units(&["abe_"]), 1, "only abe_new is new");
    assert_eq!(
        array(&config, "units"),
        vec!["abe_listed", "ABE_Other", "abe_new"]
    );
    // running again adds nothing
    assert_eq!(config.auto_units(&["abe_"]), 0);
    assert_eq!(config.auto_weapons(&["abe_"]), 1);
    assert_eq!(array(&config, "weapons"), vec!["abe_rifle"]);
}
