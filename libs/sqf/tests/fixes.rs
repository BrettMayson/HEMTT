#![allow(clippy::unwrap_used)]

//! Editors and `hemtt check --fix` replace code with the suggestions of lints

use std::{collections::BTreeSet, io::Write, sync::Arc};

use hemtt_common::config::{PDriveOption, PreprocessorOptions, ProjectConfig};
use hemtt_sqf::{Statements, analyze::analyze, parser::database::Database};
use hemtt_workspace::{
    LayerType, Workspace, WorkspacePath,
    addons::Addon,
    reporting::{Fix, Processed, WorkspaceFiles},
};

fn parse(path: &WorkspacePath, database: &Database) -> Option<(Processed, Statements)> {
    let processed =
        hemtt_preprocessor::Processor::run(path, &PreprocessorOptions::default()).ok()?;
    let statements = hemtt_sqf::parser::run(database, &processed).ok()?;
    Some((processed, statements))
}

/// Apply every suggestion for the lint fixtures on its own, there has to be valid code left
#[test]
fn suggestions_can_replace_the_code() {
    let fixtures = Workspace::builder()
        .physical(&"tests/lints".into(), LayerType::Source)
        .finish(None, false, &PDriveOption::Disallow)
        .unwrap();
    let memory = Workspace::builder()
        .memory()
        .finish(None, false, &PDriveOption::Disallow)
        .unwrap();
    let config =
        ProjectConfig::from_file(std::path::Path::new("tests/lints/project_tests.toml")).unwrap();
    let database = Arc::new(Database::a3(false));
    let mut fixed = BTreeSet::new();
    let mut broken = Vec::new();
    for entry in fs_err::read_dir("tests/lints").unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if std::path::Path::new(&name)
            .extension()
            .is_none_or(|ext| ext != "sqf")
        {
            continue;
        }
        let path = fixtures.join(&name).unwrap();
        let Some((processed, statements)) = parse(&path, &database) else {
            continue;
        };
        let (codes, _) = analyze(
            &statements,
            Some(&config),
            &processed,
            Arc::new(Addon::test_addon()),
            database.clone(),
            None,
        );
        let files = WorkspaceFiles::new();
        for fix in codes
            .iter()
            .filter_map(|code| Some((code.ident(), Fix::of(&code.diagnostic()?, &files)?)))
        {
            let (ident, fix) = fix;
            if fix.file != path {
                continue;
            }
            let mut content = path.read_to_string().unwrap();
            content.replace_range(fix.range, &fix.replacement);
            let changed = memory.join(format!("{}_{name}", fixed.len())).unwrap();
            changed
                .create_file()
                .unwrap()
                .write_all(content.as_bytes())
                .unwrap();
            if parse(&changed, &database).is_none() {
                broken.push(format!(
                    "{name}: {ident} replaced `{}` with `{}`",
                    fix.original, fix.replacement
                ));
            }
            fixed.insert((name.clone(), ident, fix.original));
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n"));
    // it would also pass when there is nothing to fix
    assert!(fixed.len() > 100, "{}", fixed.len());
}
