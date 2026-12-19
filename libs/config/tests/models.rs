#![allow(clippy::unwrap_used)]

//! Lints that use the models or the `model.cfg` files of a project

use hemtt_common::config::{PDriveOption, PreprocessorOptions, ProjectConfig};
use hemtt_preprocessor::Processor;
use hemtt_workspace::{LayerType, reporting::WorkspaceFiles};

const ROOT: &str = "tests/models/";

fn lint(file: &str, code: &str) -> String {
    let project = ProjectConfig::test_project();
    let workspace = hemtt_workspace::Workspace::builder()
        .physical(&std::path::PathBuf::from(ROOT), LayerType::Source)
        .finish(Some(project.clone()), false, &PDriveOption::Disallow)
        .unwrap();
    let source = workspace.join(file).unwrap();
    let processed = Processor::run(&source, &PreprocessorOptions::default()).unwrap();
    let files = WorkspaceFiles::new();
    hemtt_config::check::check(&processed, Some(&project))
        .codes
        .iter()
        .filter(|c| c.ident() == code)
        .filter_map(|c| c.diagnostic())
        .map(|d| d.to_string(&files))
        .collect::<Vec<_>>()
        .join("\n")
        .replace('\r', "")
}

#[test]
fn c20_model_config() {
    insta::assert_snapshot!(lint("addons/main/data/model.cfg", "L-C20"));
}

#[test]
fn c12_is_not_for_model_configs() {
    assert_eq!(lint("addons/main/data/model.cfg", "L-C12"), "");
}
