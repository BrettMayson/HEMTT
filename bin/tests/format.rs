#![allow(clippy::unwrap_used)]

//! `hemtt format` on a project

mod common;

use common::{cba_project, read, run, write};
use sealed_test::prelude::*;

const MESSY: &str = "if(_a)then{\nhint \"a\"\n};\n";
const CLEAN: &str = "if (_a) then {\n    hint \"a\"\n};\n";

#[sealed_test]
fn formats_the_addons() {
    let _directory = cba_project();
    write("addons/main/messy.sqf", MESSY);
    write("addons/main/messy.hpp", "class A{\nb=1;\n};\n");
    write("tools/messy.sqf", MESSY);
    run(&["format"]).succeeds();
    assert_eq!(read("addons/main/messy.sqf"), CLEAN);
    assert_eq!(read("addons/main/messy.hpp"), "class A {\n    b = 1;\n};\n");
    assert_eq!(read("tools/messy.sqf"), MESSY);
    run(&["format", "--check"]).succeeds();
}

#[sealed_test]
fn check_changes_nothing() {
    let _directory = cba_project();
    run(&["format"]).succeeds();
    write("addons/main/messy.sqf", MESSY);
    run(&["format", "--check"]).fails();
    assert_eq!(read("addons/main/messy.sqf"), MESSY);
}

#[sealed_test]
fn only_the_paths() {
    let _directory = cba_project();
    write("addons/main/messy.sqf", MESSY);
    write("tools/messy.sqf", MESSY);
    run(&["format", "tools"]).succeeds();
    assert_eq!(read("tools/messy.sqf"), CLEAN);
    assert_eq!(read("addons/main/messy.sqf"), MESSY);
    run(&["format", "addons/main/messy.sqf"]).succeeds();
    assert_eq!(read("addons/main/messy.sqf"), CLEAN);
}

#[sealed_test]
fn uses_the_settings() {
    let _directory = cba_project();
    let project = read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{project}\n[format]\nindent = \"tab\"\nexclude = [\"addons/main/generated/*\"]\n"),
    );
    write("addons/main/messy.sqf", MESSY);
    write("addons/main/generated/messy.sqf", MESSY);
    run(&["format"]).succeeds();
    assert_eq!(
        read("addons/main/messy.sqf"),
        "if (_a) then {\n\thint \"a\"\n};\n"
    );
    assert_eq!(read("addons/main/generated/messy.sqf"), MESSY);
}

#[sealed_test]
fn a_file_with_an_error_is_left_alone() {
    let _directory = cba_project();
    write("addons/main/messy.sqf", MESSY);
    write("addons/main/broken.sqf", "_a=\"does not end;\n");
    run(&["format"]).fails();
    assert_eq!(read("addons/main/broken.sqf"), "_a=\"does not end;\n");
    assert_eq!(read("addons/main/messy.sqf"), CLEAN);
}
