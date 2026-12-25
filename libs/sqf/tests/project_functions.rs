#![allow(clippy::unwrap_used)]

use std::{path::Path, sync::Arc};

use hemtt_common::config::{PDriveOption, PreprocessorOptions, ProjectConfig};
use hemtt_sqf::{
    analyze::{create_lint_manager, inspector::project_functions::ProjectFunctions, lint_all},
    check::check,
    parser::database::Database,
};
use hemtt_workspace::{
    LayerType, Workspace,
    addons::{Addon, Location},
    reporting::WorkspaceFiles,
};

const ROOT: &str = "tests/project_functions/";

/// Check the whole project, `calls.sqf` first so it is seen before the functions
fn check_project() -> String {
    let root = Path::new(ROOT);
    let config = ProjectConfig::from_file(&root.join("project.toml")).unwrap();
    let workspace = Workspace::builder()
        .physical(&root.to_path_buf(), LayerType::Source)
        .finish(Some(config.clone()), false, &PDriveOption::Disallow)
        .unwrap();
    let database = Arc::new(Database::a3_with_workspace(&workspace, false).unwrap());
    let manager = Arc::new(create_lint_manager(Some(&config)).unwrap());

    let mut addons = Vec::new();
    let mut functions = ProjectFunctions::default();
    for (name, files) in [
        (
            "main",
            [
                "calls.sqf",
                "XEH_preInit.sqf",
                "functions/fnc_bananize.sqf",
                "functions/fnc_init.sqf",
            ]
            .as_slice(),
        ),
        ("other", &["XEH_preInit.sqf", "functions/fnc_init.sqf"]),
    ] {
        let addon = Arc::new(Addon::new(root, name.to_string(), Location::Addons).unwrap());
        for file in files {
            let path = workspace.join(format!("addons/{name}/{file}")).unwrap();
            let processed =
                hemtt_preprocessor::Processor::run(&path, &PreprocessorOptions::default())
                    .map_err(|(_, e)| e)
                    .unwrap();
            let checked = check(
                &processed,
                Some(&config),
                &addon,
                &path,
                database.clone(),
                Some(manager.clone()),
            );
            assert!(
                !checked.codes.iter().any(|code| code.ident() == "L-S12"),
                "{file} can't be fully checked before the other files are"
            );
            let mut report = checked.report.unwrap();
            functions.extend(report.take_project_functions());
            report.push_to_addon(&addon);
        }
        addons.push((*addon).clone());
    }

    lint_all(Some(&config), &addons, database, &manager, functions)
        .iter()
        .filter(|code| code.ident() == "L-S12")
        .map(|code| code.diagnostic().unwrap().to_string(&WorkspaceFiles::new()))
        .collect::<Vec<_>>()
        .join("\n")
        .replace('\r', "")
}

#[test]
fn calls_to_project_functions() {
    insta::assert_snapshot!(check_project());
}
