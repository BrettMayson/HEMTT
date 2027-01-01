#![allow(clippy::unwrap_used)]

//! `--define-macro` and `--undefine-macro`

mod common;

use std::path::Path;

use clap::Parser;
use common::{cba_project, run, write};
use hemtt::Cli;
use sealed_test::prelude::*;

/// Read a file out of the built main PBO
fn pbo_file(command: &str, name: &str) -> Vec<u8> {
    use std::io::Read;
    let mut pbo = hemtt_pbo::ReadablePbo::from(
        fs_err::File::open(format!(".hemttout/{command}/addons/tst_main.pbo")).unwrap(),
    )
    .unwrap();
    let mut file = pbo.file(name).unwrap().expect("file in pbo");
    let mut buffer = Vec::new();
    file.read_to_end(&mut buffer).unwrap();
    buffer
}

fn contains(data: &[u8], needle: &str) -> bool {
    data.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[sealed_test]
fn check_sqf() {
    let _directory = cba_project();
    write(
        "addons/main/flag.sqf",
        "#ifdef MY_MACRO\nprivate _a = ;\n#endif\nhint \"a\";\n",
    );
    run(&["check"]).succeeds();
    run(&["check", "-D", "OTHER"]).succeeds();
    for args in [
        &["-DMY_MACRO"][..],
        &["-D", "OTHER=2", "-D", "MY_MACRO"],
        &["--define-macro", "MY_MACRO"],
        &["--define-macro=MY_MACRO=1"],
    ] {
        let run = run(&[&["check"], args].concat());
        run.fails();
        run.prints("flag.sqf");
    }
    // undefined in any order
    run(&["check", "-DMY_MACRO", "-UMY_MACRO"]).succeeds();
    run(&["check", "--undefine-macro", "MY_MACRO", "-DMY_MACRO"]).succeeds();
}

#[sealed_test]
fn check_config() {
    let _directory = cba_project();
    write(
        "addons/main/data/flag.rvmat",
        "#ifdef MY_MACRO\nambient[] = {1,;\n#endif\n",
    );
    run(&["check"]).succeeds();
    let run = run(&["check", "-DMY_MACRO"]);
    run.fails();
    run.prints("flag.rvmat");
}

#[sealed_test]
fn check_value() {
    let _directory = cba_project();
    write(
        "addons/main/value.sqf",
        "#ifndef VALUE\n#define VALUE 1\n#endif\nhint VALUE;\n",
    );
    run(&["check", "-DVALUE=\"b = c\""])
        .succeeds()
        .does_not_print("value.sqf");
    // an error in the value is shown where it is used
    let run = run(&["check", "-DVALUE=1 +"]);
    run.fails();
    run.prints("value.sqf:4");
}

#[sealed_test]
fn defined_in_source_too() {
    let _directory = cba_project();
    write(
        "addons/main/value.sqf",
        "#define VALUE \"a\"\nhint VALUE;\n",
    );
    run(&["check"]).succeeds().does_not_print("PW1");
    run(&["check", "-DVALUE=1"])
        .succeeds()
        .prints("PW1")
        .prints("previously defined on the command line");
}

/// The skeleton is in a `model.cfg` that another one is checked with
#[sealed_test]
fn parent_model_config() {
    let _directory = cba_project();
    write(
        "addons/model.cfg",
        "class CfgSkeletons {\n#ifdef MY_MACRO\n    class shared { skeletonInherit = \"\"; skeletonBones[] = {}; };\n#endif\n};\n",
    );
    write(
        "addons/main/model.cfg",
        "class CfgModels {\n    class box { skeletonName = \"shared\"; };\n};\n",
    );
    run(&["check"]).prints("L-C20");
    run(&["check", "-DMY_MACRO"])
        .succeeds()
        .does_not_print("L-C20");
}

/// Macros from the command line are banned too
#[sealed_test]
fn banned_macro() {
    let _directory = cba_project();
    write(
        ".hemtt/lints.toml",
        "[sqf.banned_macros]\noptions.always = [\"FREEZE_GAME\"]\n",
    );
    run(&["check"]).succeeds();
    let run = run(&["check", "-DFREEZE_GAME"]);
    run.fails();
    run.prints("L-S28");
}

fn write_value_files() {
    write(
        "addons/main/value.sqf",
        "#ifdef MY_VALUE\nsystemChat MY_VALUE;\n#endif\nhint \"a\";\n",
    );
    let config = common::read("addons/main/config.cpp");
    write(
        "addons/main/config.cpp",
        format!("{config}\n#ifdef MY_VALUE\ntst_main_value = MY_VALUE;\n#endif\n"),
    );
}

#[sealed_test]
fn built_files() {
    let _directory = cba_project();
    write_value_files();
    for command in ["dev", "build", "release"] {
        run(&[command]).succeeds();
        let sqfc = pbo_file(command, "value.sqfc");
        assert!(!contains(&pbo_file(command, "config.bin"), "from_flag"));

        run(&[command, "-DMY_VALUE=\"from_flag\""]).succeeds();
        assert_ne!(pbo_file(command, "value.sqfc"), sqfc, "{command}");
        assert!(contains(&pbo_file(command, "config.bin"), "from_flag"));

        // nothing is kept for the next build
        run(&[command]).succeeds();
        assert_eq!(pbo_file(command, "value.sqfc"), sqfc, "{command}");
        assert!(!contains(&pbo_file(command, "config.bin"), "from_flag"));
    }
}

/// The second code block, for when the game is started with `-debug`
#[sealed_test]
fn debug_block() {
    let _directory = cba_project();
    write(
        "addons/main/debug.sqf",
        "#ifdef __A3_DEBUG__\nhint \"debug\";\n#else\nhint \"normal\";\n#endif\n",
    );
    let build = |args: &[&str]| {
        run(&[&["build"], args].concat()).succeeds();
        pbo_file("build", "debug.sqfc")
    };
    let both = build(&[]);
    let debug = build(&["-D__A3_DEBUG__"]);
    let normal = build(&["-U__A3_DEBUG__"]);
    assert!(debug.len() < both.len());
    assert!(normal.len() < both.len());
    assert_ne!(debug, normal);
}

#[sealed_test]
fn invalid_arguments() {
    let _directory = cba_project();
    for command in ["check", "dev", "build", "release", "launch"] {
        for (args, message) in [
            (&["-D1NAME"][..], "is not a macro name"),
            (&["-D", "A-B=1"], "is not a macro name"),
            (&["-DF(x)=x"], "is not a macro name"),
            (&["-D", ""], "missing"),
            (&["-D=1"], "is not a macro name"),
            (&["-D__FILE__=1"], "built-in macro"),
            (&["-DA=1\n2"], "more than one line"),
            (&["-UNAME=1"], "is not a macro name"),
            (&["-U__GAME_BUILD__"], "can't be undefined"),
        ] {
            let error = Cli::try_parse_from([&["hemtt", command], args].concat())
                .err()
                .unwrap_or_else(|| panic!("{command} {args:?} parsed"))
                .to_string();
            assert!(error.contains(message), "{command} {args:?}: {error}");
        }
    }
    assert!(!Path::new(".hemttout").exists());
}

/// Nothing is built, so the macros would do nothing
#[test]
fn not_with_quick_launch() {
    assert!(Cli::try_parse_from(["hemtt", "launch", "-Q"]).is_ok());
    assert!(Cli::try_parse_from(["hemtt", "launch", "-DA", "-UB"]).is_ok());
    assert!(Cli::try_parse_from(["hemtt", "launch", "-Q", "-DA"]).is_err());
    assert!(Cli::try_parse_from(["hemtt", "launch", "-Q", "-UA"]).is_err());
}
