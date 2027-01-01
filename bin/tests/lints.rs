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
        .prints("forward slashes are not valid in paths");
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

// FSM

fn fsm(to: &str, init: &str) -> String {
    format!(
        r#"class FSM
{{
  fsmName = "test";
  class States
  {{
    class Init
    {{
      name = "Init";
      init = /*%FSM<STATEINIT""">*/"{init}"/*%FSM</STATEINIT""">*/;
      class Links
      {{
        class done
        {{
          priority = 1.000000;
          to="{to}";
          condition=/*%FSM<CONDITION""">*/"_started"/*%FSM</CONDITION""">*/;
          action="";
        }};
      }};
    }};
    class End
    {{
      name = "End";
      init = "";
    }};
  }};
  initState="Init";
  finalStates[] = {{ "End" }};
}};
"#
    )
}

#[sealed_test]
fn fsm_without_issues() {
    let _directory = project();
    main_config("2.10", "");
    write(
        "addons/main/test.fsm",
        fsm(
            "end",
            r#"// start" \n "_started = [""a""""b""] call compile ""true"";"#,
        ),
    );
    run(&["check"])
        .prints("Checked 1 fsm files")
        .does_not_print("test.fsm:")
        .succeeds();
}

#[sealed_test]
fn fsm_unknown_state() {
    let _directory = project();
    main_config("2.10", "");
    write("addons/main/test.fsm", fsm("Edn", ""));
    run(&["check"])
        .prints("BFE1")
        .prints("state `Edn` does not exist in the FSM")
        .prints("test.fsm:15:15")
        .succeeds();
}

#[sealed_test]
fn fsm_sqf_lints() {
    let _directory = project();
    main_config("2.10", "");
    write(
        "addons/main/test.fsm",
        fsm("End", r#"_a = ""x"";" \n "_b = !(_a == ""y"");"#),
    );
    run(&["check"]).prints("L-S19").prints("test.fsm:9:59");
}

#[sealed_test]
fn fsm_sqf_syntax_error() {
    let _directory = project();
    main_config("2.10", "");
    write("addons/main/test.fsm", fsm("End", "_a = [1, 2;"));
    run(&["check"]).prints("SPE").prints("test.fsm:9:").fails();
}

// L-S72

const REMOTE_EXEC: &str = "class CfgRemoteExec {
    class Functions {
        mode = 1;
        class test_fnc_everywhere {};
        class test_fnc_server { allowedTargets = 2; };
    };
    class Commands {
        mode = 0;
    };
};
";

const REMOTE_EXEC_CALLS: &str = r#"
[] remoteExec ["test_fnc_everywhere", 0];
[] remoteExec ["test_fnc_server", 2];
[] remoteExec ["test_fnc_server", -2];
[] remoteExecCall ["test_fnc_other"];
"a" remoteExec ["hint", 0];
"#;

#[sealed_test]
fn s72_remote_exec_from_config() {
    let _directory = project();
    main_config("2.10", REMOTE_EXEC);
    write("addons/secondary/calls.sqf", REMOTE_EXEC_CALLS);
    run(&["check"]).does_not_print("L-S72");
    let result = run(&["check", "--pedantic"]);
    result
        .prints("`test_fnc_server`")
        .prints("only allowed on the server")
        .prints("`test_fnc_other`")
        .prints("it is not in `CfgRemoteExec >> Functions`")
        .prints("`hint`")
        .prints("`CfgRemoteExec >> Commands` has `mode = 0`");
    assert_eq!(result.output.matches("[L-S72]").count(), 3);
}

/// Only for the code of the mission
#[sealed_test]
fn s72_remote_exec_from_mission() {
    let _directory = project();
    main_config("2.10", "");
    write("addons/main/mission.VR/description.ext", REMOTE_EXEC);
    write("addons/main/mission.VR/calls.sqf", REMOTE_EXEC_CALLS);
    write("addons/secondary/calls.sqf", REMOTE_EXEC_CALLS);
    let result = run(&["check", "--pedantic"]);
    result.prints("mission.VR/calls.sqf:4");
    assert_eq!(result.output.matches("[L-S72]").count(), 3);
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

// L-S29

#[sealed_test]
fn s29_function_undefined_ignore() {
    let _directory = project();
    main_config("2.10", "");
    write(
        "addons/main/uses.sqf",
        "call test_events_fnc_Fired;\ncall test_events_fnc_hit;\ncall test_main_fnc_piano;\n",
    );
    let undefined = |function: &str| format!("undefined function `{function}`");
    let ignore = |pattern: &str| {
        write(
            ".hemtt/lints.toml",
            format!("[sqf.function_undefined]\noptions.ignore = [\"{pattern}\"]\n"),
        );
    };
    run(&["check"])
        .prints(&undefined("test_events_fnc_fired"))
        .prints(&undefined("test_events_fnc_hit"))
        .prints(&undefined("test_main_fnc_piano"));
    ignore("test_events_fnc_*");
    run(&["check"])
        .does_not_print("undefined function `test_events")
        .prints(&undefined("test_main_fnc_piano"));
    ignore("test_events_fnc_Fired");
    run(&["check"])
        .does_not_print(&undefined("test_events_fnc_fired"))
        .prints(&undefined("test_events_fnc_hit"));
    // without a wildcard it has to be the whole name
    ignore("test_events_fnc_fire");
    run(&["check"]).prints(&undefined("test_events_fnc_fired"));
}

// L-S79

const FUNCTION_CONFIG: &str = "class Extended_PreInit_EventHandlers {\n    class test_main {\n        init = \"call compileScript ['y\\test\\addons\\main\\XEH_preInit.sqf']\";\n    };\n};\n";

/// Define functions the way CBA does, and write a file for each
fn functions(names: &[(&str, &str)]) {
    let mut prep = String::new();
    for (name, content) in names {
        use std::fmt::Write;
        writeln!(
            prep,
            "[\"y\\test\\addons\\main\\functions\\fnc_{name}.sqf\", \"test_main_fnc_{name}\"] call CBA_fnc_compileFunction;"
        )
        .expect("can write to a string");
        write(format!("addons/main/functions/fnc_{name}.sqf"), *content);
    }
    write("addons/main/XEH_preInit.sqf", prep);
}

#[sealed_test]
fn s79_function_unused() {
    let _directory = project();
    main_config(
        "2.10",
        &format!("{FUNCTION_CONFIG}class Button {{ action = \"call test_main_fnc_config\"; }};\n"),
    );
    functions(&[
        ("nothing", "systemChat \"nothing uses this\";\n"),
        (
            "itself",
            "if (random 1 > 0.5) then {call test_main_fnc_itself};\n",
        ),
        ("code", "systemChat \"used in code\";\n"),
        ("string", "systemChat \"used in a string\";\n"),
        ("config", "systemChat \"used in a config\";\n"),
        ("debug", "systemChat \"used in debug code\";\n"),
        ("comment", "systemChat \"used in a comment\";\n"),
        (
            "public",
            "/*\n * Public: Yes\n */\nsystemChat \"for others\";\n",
        ),
        ("fsm", "systemChat \"used in an FSM\";\n"),
    ]);
    write(
        "addons/secondary/init.sqf",
        "#define EFUNC(addon,name) test_##addon##_fnc_##name\ncall EFUNC(main,code);\n[\"event\", \"test_main_fnc_string\"] call CBA_fnc_addEventHandler;\n#ifdef DEBUG_MODE_FULL\ncall EFUNC(main,debug);\n#endif\n// call EFUNC(main,comment);\n",
    );
    write(
        "addons/main/ai.fsm",
        "action = \"call test_main_fnc_fsm\";\n",
    );
    let result = run(&["check", "--pedantic"]);
    assert_eq!(result.output.matches("help[L-S79]").count(), 3);
    result
        .prints("function `test_main_fnc_nothing` is never used")
        .prints("function `test_main_fnc_itself` is never used")
        .prints("function `test_main_fnc_comment` is never used");
    run(&["check"]).does_not_print("L-S79");
}

#[sealed_test]
fn s79_cfg_functions() {
    let _directory = project();
    main_config(
        "2.10",
        "class CfgFunctions { class test { class main { file = \"y\\test\\addons\\main\\functions\"; class nothing {}; class early { preInit = 1; }; }; }; };\n",
    );
    write(
        "addons/main/functions/fn_nothing.sqf",
        "systemChat \"a\";\n",
    );
    write("addons/main/functions/fn_early.sqf", "systemChat \"b\";\n");
    run(&["check", "--pedantic"])
        .prints("function `test_fnc_nothing` is never used")
        .does_not_print("test_fnc_early");
    write(
        ".hemtt/lints.toml",
        "[sqf.function_unused]\noptions.ignore = [\"test_fnc_N*\"]\n",
    );
    run(&["check", "--pedantic"]).does_not_print("L-S79");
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

// L-S74

#[sealed_test]
fn s74_check_all() {
    let _directory = project();
    main_config("2.10", "");
    write(
        "addons/main/local.sqf",
        "cursorObject setFuel 1;\nvehicle player setFuel 1;\n{ _x allowDamage false } forEach (allUnits - [player]);\n",
    );
    run(&["check"])
        .prints("help[L-S74]")
        .prints("`cursorObject` can be remote")
        .does_not_print("`vehicle player` can be remote")
        .does_not_print("`allUnits` can be remote");
    write(
        ".hemtt/lints.toml",
        "[sqf.local_argument]\noptions.check_all = true\n",
    );
    run(&["check"])
        .prints("`cursorObject` can be remote")
        .prints("`vehicle player` can be remote")
        .prints("`allUnits` can be remote");
}

// Lint config

#[sealed_test]
fn unknown_lint_config_does_not_skip_sqf() {
    let _directory = project();
    main_config("2.10", "");
    write(".hemtt/lints.toml", "[sqf]\ncommand_cas = false\n");
    write("addons/main/broken.sqf", "private _a = ;\n");
    let result = run(&["check"]);
    result.fails();
    result
        .prints("`sqf.command_cas` does not exist")
        .prints("error[SPE2]");
}

#[sealed_test]
fn unknown_lint_config_still_compiles_sqf() {
    let _directory = project();
    main_config("2.10", "");
    write(".hemtt/lints.toml", "[sqf]\ncommand_cas = false\n");
    run(&["build"])
        .succeeds()
        .prints("`sqf.command_cas` does not exist");
    let pbo = fs_err::read(".hemttout/build/addons/test_main.pbo").unwrap();
    assert!(
        pbo.windows(9).any(|name| name == b"init.sqfc"),
        "the SQF is not compiled"
    );
}
