#![allow(clippy::unwrap_used)]

//! `hemtt check` end to end: which problems fail the command, and how
//! `--error-on-all`, `--pedantic` and the project's lint config change that.

mod common;

use common::{cba_project, fixture, run, write};
use hemtt::Error;
use hemtt_test::directory::TemporaryDirectory;
use sealed_test::prelude::*;

/// `workspace_simple` with its warnings fixed, so it checks with no diagnostics
#[must_use]
fn clean_workspace() -> TemporaryDirectory {
    let directory = fixture("workspace_simple");
    write("addons/main/$PBOPREFIX$", "y\\test\\addons\\main");
    write("addons/secondary/$PBOPREFIX$", "y\\test\\addons\\secondary");
    let config = common::read("addons/main/config.cpp")
        .replace("\\a\\b\\addons\\secondary", "\\y\\test\\addons\\secondary");
    write("addons/main/config.cpp", config);
    write(
        "addons/main/init.sqf",
        "private _test = 0;\nprivate _text = \"\";\n{\n    _text = str (_test + _x);\n} forEach [1,2,3,4];\nsystemChat _text;\n",
    );
    directory
}

#[sealed_test]
fn clean_project_passes_even_with_error_on_all() {
    let _directory = clean_workspace();
    run(&["check"])
        .succeeds()
        .does_not_print("warning[")
        .does_not_print("error[");
    run(&["check", "--error-on-all"]).succeeds();
}

#[sealed_test]
fn sqf_syntax_error_fails() {
    let _directory = clean_workspace();
    write("addons/main/broken.sqf", "private _a = ;\n");
    let result = run(&["check"]);
    assert!(matches!(result.fails(), Error::ReportFailed));
    result
        .prints("error[SPE2]")
        // the `;` where a value is missing, not the `=` before it
        .prints("addons/main/broken.sqf:1:14");
}

#[sealed_test]
fn config_error_fails() {
    let _directory = clean_workspace();
    write(
        "addons/main/config.cpp",
        "class CfgPatches {\n    class test_main {\n        units[] = {};\n    };\n};\nclass Broken {\n    value = 1\n};\n",
    );
    let result = run(&["check"]);
    result.fails();
    result.prints("addons/main/config.cpp");
}

#[sealed_test]
fn preprocessor_error_fails() {
    let _directory = clean_workspace();
    write(
        "addons/main/config.cpp",
        "#include \"does_not_exist.hpp\"\nclass CfgPatches {};\n",
    );
    let result = run(&["check"]);
    result.fails();
    result.prints("does_not_exist.hpp");
}

#[sealed_test]
fn warnings_only_fail_with_error_on_all() {
    // `workspace_simple` reports pboprefix warnings
    let _directory = fixture("workspace_simple");
    run(&["check"])
        .succeeds()
        .prints("warning[INVALID-PBOPREFIX]");
    let result = run(&["check", "--error-on-all"]);
    assert!(matches!(result.fails(), Error::ReportFailed));
}

#[sealed_test]
fn help_only_fails_with_error_on_all() {
    let _directory = clean_workspace();
    write("addons/main/undefined.sqf", "systemChat str _undefined;\n");
    run(&["check"]).succeeds().prints("help[L-S13]");
    run(&["check", "-e"]).fails();
}

#[sealed_test]
fn pedantic_enables_more_lints() {
    let _directory = clean_workspace();
    write("addons/main/shadowed.sqf", SHADOWED);
    run(&["check"]).succeeds().does_not_print("L-S15");
    run(&["check", "--pedantic"])
        .succeeds()
        .prints("help[L-S15]")
        .prints("shadowing variable `_a`");
}

/// What a called function might use is only reported with `--pedantic`
#[sealed_test]
fn pedantic_unused_before_calls() {
    let _directory = clean_workspace();
    write(
        "addons/main/unused.sqf",
        "private _maybe = 1;\n[] call my_fnc_a;\nprivate _unused = 2;\n",
    );
    run(&["check"])
        .succeeds()
        .prints("unused variable `_unused`")
        .does_not_print("`_maybe`");
    run(&["check", "--pedantic"])
        .succeeds()
        .prints("unused variable `_unused`")
        .prints("unused variable `_maybe`");
}

/// Players can only edit what is saved in their profile
#[sealed_test]
fn pedantic_user_code_in_ui_namespace() {
    let _directory = clean_workspace();
    write(
        "addons/main/user.sqf",
        "call (profileNamespace getVariable 'my_saved');\ncall (uiNamespace getVariable 'my_cached');\n",
    );
    run(&["check"])
        .prints("variable `my_saved` may be user code")
        .does_not_print("my_cached");
    run(&["check", "--pedantic"])
        .prints("variable `my_saved` may be user code")
        .prints("variable `my_cached` may be user code");
}

#[sealed_test]
fn project_config_disables_a_lint() {
    let _directory = clean_workspace();
    write("addons/main/undefined.sqf", "systemChat str _undefined;\n");
    let project = common::read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{project}\n[lints.sqf]\nundefined = false\n"),
    );
    run(&["check", "-e"]).succeeds().does_not_print("L-S13");
}

#[sealed_test]
fn project_config_raises_a_lint_to_error() {
    let _directory = clean_workspace();
    write("addons/main/undefined.sqf", "systemChat str _undefined;\n");
    let project = common::read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{project}\n[lints.sqf]\nundefined = \"Error\"\n"),
    );
    let result = run(&["check"]);
    result.fails();
    result.prints("error[L-S13]");
}

#[sealed_test]
fn pedantic_does_not_override_disabled_lints() {
    let _directory = clean_workspace();
    write("addons/main/unused.sqf", "private _unused = 1;\n");
    let project = common::read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{project}\n[lints.sqf]\nunused = false\n"),
    );
    run(&["check", "--pedantic"])
        .succeeds()
        .does_not_print("L-S14");
}

#[sealed_test]
fn unknown_lint_in_config_is_reported() {
    let _directory = clean_workspace();
    let project = common::read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{project}\n[lints.sqf]\nnot_a_real_lint = false\n"),
    );
    run(&["check"]).prints("not_a_real_lint");
}

#[sealed_test]
fn check_does_not_write_build_output() {
    let _directory = clean_workspace();
    run(&["check"]).succeeds();
    assert!(!std::path::Path::new(".hemttout/build").exists());
    assert!(!std::path::Path::new(".hemttout/dev").exists());
    assert!(!std::path::Path::new(".hemttout/release").exists());
}

#[sealed_test]
fn missing_project_config_fails() {
    let _directory = TemporaryDirectory::new();
    write("addons/main/config.cpp", "class CfgPatches {};\n");
    run(&["check"]).fails();
}

// `-L`, explicit lints

/// Only reported by the pedantic S15
const SHADOWED: &str = "private _a = 1;\nsystemChat str _a;\nprivate _a = 2;\nsystemChat str _a;\n";

const IF_NOT_ELSE: &str = "if (!alive player) then { systemChat 'a' } else { systemChat 'b' };\n";

#[sealed_test]
fn explicit_lint_enables_a_disabled_lint() {
    // S11 is disabled by default, not even `--pedantic` enables it
    let _directory = clean_workspace();
    write("addons/main/not.sqf", IF_NOT_ELSE);
    run(&["check", "--pedantic"])
        .succeeds()
        .does_not_print("L-S11");
    for name in ["S11", "s11", "L-S11", "l-s11", "if_not_else", "IF_NOT_ELSE"] {
        run(&["check", "-L", name]).succeeds().prints("help[L-S11]");
    }
}

#[sealed_test]
fn explicit_lint_only_enables_the_named_lint() {
    let _directory = clean_workspace();
    write("addons/main/not.sqf", IF_NOT_ELSE);
    write("addons/main/shadowed.sqf", SHADOWED);
    run(&["check", "-L", "S11"])
        .succeeds()
        .prints("L-S11")
        .does_not_print("L-S15");
    run(&["check", "-L", "S11", "-L", "shadowed"])
        .succeeds()
        .prints("L-S11")
        .prints("L-S15");
}

#[sealed_test]
fn explicit_lint_overrides_project_config() {
    let _directory = clean_workspace();
    write("addons/main/unused.sqf", "private _unused = 1;\n");
    let project = common::read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{project}\n[lints.sqf]\nunused = false\n"),
    );
    run(&["check", "-L", "S14"]).succeeds().prints("L-S14");
}

#[sealed_test]
fn explicit_lint_keeps_configured_severity() {
    let _directory = clean_workspace();
    write("addons/main/not.sqf", IF_NOT_ELSE);
    let project = common::read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{project}\n[lints.sqf.if_not_else]\nseverity = \"Error\"\nenabled = false\n"),
    );
    let result = run(&["check", "-L", "S11"]);
    result.fails();
    result.prints("error[L-S11]");
}

#[sealed_test]
fn explicit_lint_unknown_fails_with_suggestion() {
    let _directory = clean_workspace();
    let result = run(&["check", "-L", "if_not_els"]);
    assert!(matches!(result.fails(), Error::ReportFailed));
    result
        .prints("no lint found for `if_not_els`")
        .prints("if_not_else");
}

#[sealed_test]
fn explicit_config_lint() {
    // C14 lists every unused external class instead of a summary when named
    let _directory = clean_workspace();
    let externals = (0..8)
        .map(|i| format!("class External{i};\n"))
        .collect::<Vec<_>>()
        .concat();
    let config = common::read("addons/main/config.cpp");
    write("addons/main/config.cpp", format!("{externals}{config}"));
    run(&["check"])
        .succeeds()
        .prints("there are 8 unused external classes")
        .prints("hemtt check -Lc14");
    let explicit = run(&["check", "-Lc14"]);
    explicit.succeeds().does_not_print("there are 8");
    for i in 0..8 {
        explicit.prints(&format!("external class External{i} is never used"));
    }
}

/// Files other than `config.cpp` are replaced by their rapified version, the
/// report should show what was checked
#[sealed_test]
fn shows_the_source_of_rapified_files() {
    let _directory = cba_project();
    write(
        "addons/main/data/box.rvmat",
        "ambient[] = {1, 1, 1, 1};\nspecularPower = \"10 + 10\";\n",
    );
    run(&["check"])
        .prints("L-C12")
        .prints("box.rvmat:2:18")
        .prints("10 + 10");
}

/// Files of the game are only known when the P drive is required
#[sealed_test]
fn missing_game_files() {
    // conflicts with real cba on actual p-drive, just skip test
    if std::path::Path::new("p:").exists() {
        return;
    }
    let _directory = cba_project();
    let mut pbo = hemtt_pbo::WritablePbo::new();
    pbo.add_file("data\\tst_real.paa", std::io::Cursor::new(vec![1]))
        .unwrap();
    fs_err::create_dir_all("arma3/Addons").unwrap();
    pbo.write(
        &mut fs_err::File::create("arma3/Addons/ui_f.pbo").unwrap(),
        true,
    )
    .unwrap();
    write(
        "addons/main/functions/fnc_files.sqf",
        r#"[
    "\a3\ui_f\data\tst_fake.paa",
    "a3\ui_f\data\TST_REAL.paa",
    "\a3\tst_unknown\data\tst_other.paa"
]
"#,
    );
    run(&["check"]).does_not_print("tst_fake").succeeds();

    let project = common::read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{project}\n[hemtt.check]\npdrive = \"require\"\n"),
    );
    run(&["check"])
        .prints("L-S32")
        .prints(r"file '\a3\ui_f\data\tst_fake.paa' was not found in the game")
        .does_not_print("TST_REAL")
        .does_not_print("tst_other")
        .succeeds();
}

const NOT: &str = "hint str !(_this == 1);\n";

#[sealed_test]
fn baseline_hides_what_is_known() {
    let _directory = clean_workspace();
    write("addons/main/old.sqf", format!("{NOT}{NOT}"));
    run(&["check", "--baseline-write", "baseline.json"])
        .prints("Wrote a baseline with 2 reports")
        .does_not_print("L-S19")
        .succeeds();
    run(&["check", "-e", "--baseline-file", "baseline.json"])
        .prints("2 of 2 reports are in the baseline")
        .does_not_print("L-S19")
        .succeeds();

    // Moved to other lines
    write(
        "addons/main/old.sqf",
        format!("hint 'new';\n\nif (true) then {{\n    {NOT}}};\n{NOT}"),
    );
    run(&["check", "-e", "--baseline-file", "baseline.json"])
        .does_not_print("L-S19")
        .succeeds();

    // One more of the same
    write("addons/main/old.sqf", format!("{NOT}{NOT}{NOT}"));
    let result = run(&["check", "-e", "--baseline-file", "baseline.json"]);
    assert!(matches!(result.fails(), Error::ReportFailed));
    assert_eq!(result.output.matches("[L-S19]").count(), 1);

    // In another file
    write("addons/main/old.sqf", format!("{NOT}{NOT}"));
    write("addons/main/new.sqf", NOT);
    let result = run(&["check", "--baseline-file", "baseline.json"]);
    result.prints("new.sqf:1:10").does_not_print("BCCW1");
    assert_eq!(result.output.matches("[L-S19]").count(), 1);
}

#[sealed_test]
fn baseline_is_stale() {
    let _directory = clean_workspace();
    write("addons/main/old.sqf", format!("{NOT}{NOT}"));
    run(&["check", "--baseline-write", "baseline.json"]).succeeds();
    write("addons/main/old.sqf", "hint 'fixed';\n");
    run(&["check", "--baseline-file", "baseline.json"])
        .prints("warning[BCCW1]")
        .prints("2 reports in the baseline no longer exist:")
        .prints("addons/main/old.sqf: L-S19 unneeded `!` (2 times)")
        .succeeds();
    run(&["check", "-e", "--baseline-file", "baseline.json"]).fails();
}

/// The checks stop after an error, so what comes after is not known
#[sealed_test]
fn baseline_with_errors() {
    let _directory = clean_workspace();
    write("addons/main/old.sqf", NOT);
    run(&["check", "--baseline-write", "baseline.json"]).succeeds();
    write("addons/main/old.sqf", "private _a = ;\n");
    run(&["check", "--baseline-file", "baseline.json"])
        .prints("error[SPE2]")
        .does_not_print("BCCW1")
        .fails();
    let before = common::read("baseline.json");
    run(&["check", "--baseline-write", "baseline.json"])
        .prints("The baseline was not written")
        .prints("error[SPE2]")
        .fails();
    assert_eq!(before, common::read("baseline.json"));
}

#[sealed_test]
fn baseline_is_not_valid() {
    let _directory = clean_workspace();
    run(&["check", "--baseline-file", "missing.json"]).fails();
    write("baseline.json", "{}");
    assert!(matches!(
        run(&["check", "--baseline-file", "baseline.json"]).fails(),
        Error::Baseline(..)
    ));
    write("baseline.json", r#"{"version": 99, "entries": []}"#);
    assert!(
        run(&["check", "--baseline-file", "baseline.json"])
            .fails()
            .to_string()
            .contains("version 99 is not supported")
    );
}

// `--format`

/// The report is on one line, after the logs
fn report(result: &common::Run) -> serde_json::Value {
    let line = result
        .output
        .lines()
        .find(|line| line.starts_with('{'))
        .expect("a report");
    serde_json::from_str(line).expect("valid JSON")
}

#[sealed_test]
fn format_json() {
    let _directory = clean_workspace();
    write(
        "addons/main/case.sqf",
        "systemChat \"ü\"; {} foreach [1];\n",
    );
    let result = run(&["check", "--format", "json"]);
    let json = report(result.succeeds());
    assert_eq!(json["version"], 1);
    assert_eq!(json["success"], true);
    assert_eq!(json["errors"], 0);
    let entry = json["reports"]
        .as_array()
        .expect("an array")
        .iter()
        .find(|entry| entry["code"] == "L-S04")
        .expect("L-S04 is reported");
    assert_eq!(entry["severity"], "help");
    assert_eq!(entry["file"], "addons/main/case.sqf");
    assert_eq!(entry["line"], 1);
    // in characters
    assert_eq!(entry["column"], 20);
    assert_eq!(entry["end_column"], 27);
    assert_eq!(entry["suggestions"][0], "forEach");
    assert_eq!(entry["fix"]["column"], 20);
    assert_eq!(entry["fix"]["end_column"], 27);
    assert_eq!(entry["fix"]["replacement"], "forEach");
    // the report for people isn't there as well
    result.does_not_print("help[L-S04]");
}

/// Only suggestions that fit the code are a fix, with all of the brackets in its range
#[sealed_test]
fn format_json_fix() {
    let _directory = clean_workspace();
    let line = "private _last = (_this + [1]) select (count (_this + [1]) - 1);";
    write(
        "addons/main/fix.sqf",
        format!("{line}\nprivate \"_a\";\n_a = _last;\n_a\n"),
    );
    let json = report(&run(&["check", "--format", "json"]));
    let entry = |code: &str| {
        json["reports"]
            .as_array()
            .expect("an array")
            .iter()
            .find(|entry| entry["code"] == code)
            .unwrap_or_else(|| panic!("{code} is reported"))
            .clone()
    };
    // `private _a = <value>` is only an example
    let example = entry("L-S38");
    assert!(example["suggestions"][0].is_string());
    assert!(example["fix"].is_null());

    let fix = &entry("L-S27")["fix"];
    let column = |name: &str| usize::try_from(fix[name].as_u64().expect("a number")).expect("fits");
    let mut fixed = line.to_string();
    fixed.replace_range(
        column("column") - 1..column("end_column") - 1,
        fix["replacement"].as_str().expect("a string"),
    );
    assert_eq!(fixed, "private _last = _this + [1] select -1;");
}

#[sealed_test]
fn format_json_failure() {
    let _directory = clean_workspace();
    write("addons/main/broken.sqf", "private _x = ;\n");
    let result = run(&["check", "--format", "json"]);
    result.fails();
    let json = report(&result);
    assert_eq!(json["success"], false);
    assert_ne!(json["errors"], 0);
}

#[sealed_test]
fn format_sarif() {
    let _directory = clean_workspace();
    write("addons/main/my case.sqf", "{} foreach [1];\n");
    let sarif = report(run(&["check", "--format", "sarif"]).succeeds());
    assert_eq!(sarif["version"], "2.1.0");
    let run = &sarif["runs"][0];
    let result = run["results"]
        .as_array()
        .expect("an array")
        .iter()
        .find(|result| result["ruleId"] == "L-S04")
        .expect("L-S04 is reported");
    assert_eq!(result["level"], "note");
    let location = &result["locations"][0]["physicalLocation"];
    assert_eq!(
        location["artifactLocation"]["uri"],
        "addons/main/my%20case.sqf"
    );
    assert_eq!(location["region"]["startColumn"], 4);
    let rule = run["tool"]["driver"]["rules"]
        .as_array()
        .expect("an array")
        .iter()
        .find(|rule| rule["id"] == "L-S04")
        .expect("the lint is described");
    assert_eq!(rule["name"], "command_case");
}

/// Messages used to start with an uppercase letter
#[sealed_test]
fn baseline_from_before_lowercase_messages() {
    let _directory = clean_workspace();
    write("addons/main/undefined.sqf", "systemChat str _missing;\n");
    run(&["check", "--baseline-write", "baseline.json"]).succeeds();
    let baseline = fs_err::read_to_string("baseline.json").expect("read baseline");
    assert!(baseline.contains("\"undefined variable"), "{baseline}");
    write(
        "baseline.json",
        baseline.replace("\"undefined variable", "\"Undefined variable"),
    );
    run(&["check", "--baseline-file", "baseline.json"])
        .succeeds()
        .does_not_print("L-S13")
        .does_not_print("BCCW1");
}

/// Append a button with SQF in its handlers to a config of the clean workspace
fn write_handlers(handlers: &str) {
    let config = common::read("addons/main/config.cpp");
    write(
        "addons/main/config.cpp",
        format!("{config}class RscTest {{\n{handlers}\n}};\n"),
    );
}

#[sealed_test]
fn sqf_in_config_is_checked() {
    let _directory = clean_workspace();
    write_handlers(r#"onLoad = "hint ""a""; private _a = ;";"#);
    let line = common::read("addons/main/config.cpp")
        .lines()
        .position(|line| line.starts_with("onLoad"))
        .unwrap()
        + 1;
    let result = run(&["check"]);
    assert!(matches!(result.fails(), Error::ReportFailed));
    result
        .prints("error[SPE2]")
        // the `;` where a value is missing, after the escaped quotes
        .prints(&format!("addons/main/config.cpp:{line}:36"));
}

/// Which entries are handlers comes from the wiki, not everything that starts with `on` is
#[sealed_test]
fn sqf_in_config_is_checked_for_all_ui_events() {
    let _directory = clean_workspace();
    write_handlers(r#"onTreeSelChanged = "private _a = ;";"#);
    run(&["check"]).prints("error[SPE2]");
}

#[sealed_test]
fn text_in_config_is_not_an_event() {
    let _directory = clean_workspace();
    write_handlers(r#"onlyText = "private _a = ;";"#);
    run(&["check"]).succeeds().does_not_print("SPE2");
}

#[sealed_test]
fn sqf_in_config_can_have_multiple_lines() {
    let _directory = clean_workspace();
    write_handlers(r#"onLoad = "hint 'a';" \n "hint 'b';";"#);
    run(&["check"]).succeeds().does_not_print("error[");
}

#[sealed_test]
fn sqf_file_lints_do_not_check_configs() {
    let _directory = clean_workspace();
    write(
        ".hemtt/lints/forbid.toml",
        "message = \"forbidden\"\n[sqf.file]\npatterns = [\"RscTest\"]\n",
    );
    write_handlers("onLoad = \"hint 'a';\";\nonUnload = \"hint 'b';\";");
    run(&["check"]).succeeds().does_not_print("forbidden");
    // the lint does work
    write("addons/main/forbidden.sqf", "hint \"RscTest\";\n");
    run(&["check"]).prints("forbidden");
}
