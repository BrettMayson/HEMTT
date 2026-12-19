#![allow(clippy::unwrap_used)]

//! Lints that need a whole project to run, so they can't be covered by the
//! fixture tests in their own crates.

mod common;

use common::{fixture, run, write};
use hemtt_test::directory::TemporaryDirectory;
use sealed_test::prelude::*;

/// `workspace_simple` with its prefixes fixed
#[must_use]
fn project() -> TemporaryDirectory {
    let directory = fixture("workspace_simple");
    write("addons/main/$PBOPREFIX$", "y\\test\\addons\\main");
    write("addons/secondary/$PBOPREFIX$", "y\\test\\addons\\secondary");
    write("addons/secondary/config.cpp", "class CfgPatches {};\n");
    write("addons/main/init.sqf", "systemChat 'hi';\n");
    directory
}

fn main_config(required_version: &str, body: &str) {
    write(
        "addons/main/config.cpp",
        format!(
            "class CfgPatches {{\n    class test_main {{\n        units[] = {{}};\n        weapons[] = {{}};\n        requiredVersion = {required_version};\n        requiredAddons[] = {{}};\n    }};\n}};\n{body}"
        ),
    );
}

// L-S01

#[sealed_test]
fn s01_command_newer_than_required_version() {
    let _directory = project();
    main_config("2.10", "");
    // `isEqualRef` was added in 2.12
    write(
        "addons/main/new.sqf",
        "systemChat str (player isEqualRef player);\n",
    );
    let result = run(&["check"]);
    result.fails();
    result
        .prints("error[L-S01]")
        .prints("command `isEqualRef` requires version 2.12")
        .prints("`CfgPatches` entry requires version 2.10");
}

#[sealed_test]
fn s01_command_within_required_version() {
    let _directory = project();
    main_config("2.12", "");
    write(
        "addons/main/new.sqf",
        "systemChat str (player isEqualRef player);\n",
    );
    run(&["check"]).succeeds().does_not_print("L-S01");
}

// L-C16

#[sealed_test]
fn c16_missing_file_in_config() {
    let _directory = project();
    main_config(
        "2.10",
        "class CfgVehicles {\n    class test_thing {\n        picture = \"\\y\\test\\addons\\main\\data\\missing.paa\";\n    };\n};\n",
    );
    run(&["check"]).prints("L-C16").prints("data\\missing.paa");
}

#[sealed_test]
fn c16_existing_file_in_config() {
    let _directory = project();
    write("addons/main/data/present.paa", "not really a paa");
    main_config(
        "2.10",
        "class CfgVehicles {\n    class test_thing {\n        picture = \"\\y\\test\\addons\\main\\data\\present.paa\";\n    };\n};\n",
    );
    run(&["check"]).does_not_print("L-C16");
}

#[sealed_test]
fn c16_forward_slashes_are_reported() {
    let _directory = project();
    write("addons/main/data/present.paa", "not really a paa");
    main_config(
        "2.10",
        "class CfgVehicles {\n    class test_thing {\n        picture = \"/y/test/addons/main/data/present.paa\";\n    };\n};\n",
    );
    run(&["check"])
        .prints("L-C16")
        .prints("Forward slashes are not valid in paths");
}

#[sealed_test]
fn c16_files_outside_the_project_are_ignored() {
    let _directory = project();
    main_config(
        "2.10",
        "class CfgVehicles {\n    class test_thing {\n        picture = \"\\a3\\ui_f\\data\\icon.paa\";\n    };\n};\n",
    );
    run(&["check"]).does_not_print("L-C16");
}

// L-C24

/// Writes the config of an addon, with the addons it requires
fn addon_config(addon: &str, name: &str, required: &str, body: &str) {
    write(
        format!("addons/{addon}/config.cpp"),
        format!(
            "class CfgPatches {{\n    class {name} {{\n        units[] = {{}};\n        weapons[] = {{}};\n        requiredVersion = 2.10;\n        requiredAddons[] = {{{required}}};\n    }};\n}};\n{body}"
        ),
    );
}

const USES_MAIN: &str = "class CfgVehicles {\n    class test_box;\n    class test_crate;\n    class test_red_box: test_box {};\n    class test_red_crate: test_crate {};\n};\n";
const DEFINES: &str = "class CfgVehicles {\n    class test_box {};\n    class test_crate {};\n};\n";

#[sealed_test]
fn c24_missing_required_addon() {
    let _directory = project();
    addon_config("main", "test_main", "", DEFINES);
    addon_config("secondary", "test_secondary", "\"A3_Data_F\"", USES_MAIN);
    let result = run(&["check"]);
    result
        .prints("`test_box` is from `test_main`, which is not a required addon")
        .prints("1 other class is from the same addon")
        .prints("add `test_main` to `requiredAddons[]`");
    assert_eq!(result.output.matches("warning[L-C24]").count(), 1);
}

#[sealed_test]
fn c24_required_through_another_addon() {
    let _directory = project();
    write("addons/third/$PBOPREFIX$", "y\\test\\addons\\third");
    addon_config("main", "test_main", "", DEFINES);
    addon_config("third", "test_third", "\"test_main\"", "");
    addon_config("secondary", "test_secondary", "\"Test_Third\"", USES_MAIN);
    run(&["check"]).does_not_print("L-C24");
}

#[sealed_test]
fn c24_unknown_required_addon() {
    let _directory = project();
    addon_config("main", "test_main", "\"CBA_main\"", "");
    addon_config("secondary", "test_secondary", "\"test_mian\"", "");
    run(&["check"])
        .prints("required addon `test_mian` does not exist in the project")
        .prints("did you mean `test_main`?")
        .does_not_print("cba_main");
}

#[sealed_test]
fn c24_circular_required_addons() {
    let _directory = project();
    addon_config("main", "test_main", "\"test_secondary\"", "");
    addon_config("secondary", "test_secondary", "\"test_main\"", "");
    let result = run(&["check"]);
    result
        .prints("addons require each other")
        .prints("test_main -> test_secondary -> test_main");
    assert_eq!(result.output.matches("warning[L-C24]").count(), 1);
}

#[sealed_test]
fn c24_config_in_subfolder() {
    let _directory = project();
    addon_config("main", "test_main", "", DEFINES);
    addon_config("main/sub", "test_main_sub", "", USES_MAIN);
    run(&["check"]).does_not_print("L-C24");
}

// L-S76

#[sealed_test]
fn s76_delete_each_needs_the_version() {
    let _directory = project();
    write(
        "addons/main/delete.sqf",
        "params [\"_objects\", \"_vehicle\"];\n{ deleteVehicle _x } forEach _objects;\n{ _vehicle deleteVehicleCrew _x } forEach crew _vehicle;\n",
    );
    main_config("2.16", "");
    run(&["check"])
        .prints("`deleteVehicleCrew` can delete all")
        .does_not_print("`deleteVehicle` can delete all");
    main_config("2.18", "");
    run(&["check"])
        .prints(": deleteVehicle _objects")
        .prints(": deleteVehicleCrew _vehicle");
}
