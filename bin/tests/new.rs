#![allow(clippy::unwrap_used)]

mod common;

use std::{
    path::Path,
    process::{Command, Stdio},
};

use common::{read, run, write};
use hemtt_test::directory::TemporaryDirectory;
use sealed_test::prelude::*;

const REQUIRED: [&str; 6] = [
    "--name",
    "Advanced Banana Environment",
    "--author",
    "ABE Team",
    "--prefix",
    "abe",
];

/// Run `hemtt new test` with the details of the project, and `args`
fn new(args: &[&str]) -> common::Run {
    run(&[&["new", "test"], &REQUIRED[..], args].concat())
}

#[sealed_test]
fn new_without_prompts_uses_defaults() {
    let _directory = TemporaryDirectory::new();
    new(&[]).succeeds();
    assert_eq!(
        read("test/.hemtt/project.toml"),
        "name = \"Advanced Banana Environment\"\nauthor = \"ABE Team\"\nprefix = \"abe\"\nmainprefix = \"z\"\n"
    );
    assert!(Path::new("test/addons").is_dir());
    assert!(Path::new("test/.git").is_dir());
    assert!(read("test/.gitignore").contains("*.hemttprivatekey"));
    assert!(!Path::new("test/LICENSE").exists());
}

#[sealed_test]
fn new_with_every_option() {
    let _directory = TemporaryDirectory::new();
    new(&["--mainprefix", "x", "--license", "mit"]).succeeds();
    assert!(read("test/.hemtt/project.toml").contains("mainprefix = \"x\""));
    let license = read("test/LICENSE");
    assert!(license.contains("MIT"), "{license}");
    assert!(license.contains("ABE Team"), "{license}");
}

#[sealed_test]
fn new_project_can_be_checked() {
    let _directory = TemporaryDirectory::new();
    // Quotes and backslashes must not break the config
    run(&[
        "new",
        "test",
        "--name",
        r#"The "Best" \ Mod"#,
        "--author",
        "ABE Team",
        "--prefix",
        "abe",
        "--license",
        "none",
    ])
    .succeeds();
    std::env::set_current_dir("test").unwrap();
    write("addons/main/$PBOPREFIX$", "z\\abe\\addons\\main");
    write(
        "addons/main/config.cpp",
        "class CfgPatches {\n    class abe_main {\n        units[] = {};\n        weapons[] = {};\n        requiredVersion = 2.20;\n        requiredAddons[] = {\"A3_Data_F\"};\n    };\n};\n",
    );
    write(
        ".hemtt/project.toml",
        format!(
            "{}\n[version]\nmajor = 0\nminor = 1\npatch = 0\ngit_hash = 0\n",
            read(".hemtt/project.toml")
        ),
    );
    run(&["check"]).succeeds().prints(r#"The "Best" \ Mod"#);
}

#[sealed_test]
fn new_does_not_replace_a_folder() {
    let _directory = TemporaryDirectory::new();
    write("test/keep.txt", "keep");
    new(&[]).fails();
    assert_eq!(read("test/keep.txt"), "keep");
    assert!(!Path::new("test/.hemtt").exists());
}

#[sealed_test]
fn new_without_a_terminal_lists_the_missing_options() {
    let _directory = TemporaryDirectory::new();
    // The tests may be running in a terminal, so run it without one
    let output = Command::new(env!("CARGO_BIN_EXE_hemtt"))
        .args(["new", "test", "--author", "ABE Team"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let printed = [output.stdout, output.stderr].concat();
    let printed = String::from_utf8_lossy(&printed);
    assert!(printed.contains("Add --name, --prefix"), "{printed}");
    assert!(!Path::new("test").exists());
}
