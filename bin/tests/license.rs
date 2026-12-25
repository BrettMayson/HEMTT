#![allow(clippy::unwrap_used)]

mod common;

use std::{
    path::Path,
    process::{Command, Output, Stdio},
};

use common::{read, run, write};
use hemtt_test::directory::TemporaryDirectory;
use sealed_test::prelude::*;

/// A project with an author, so `hemtt license` has nothing to ask
fn project() -> TemporaryDirectory {
    let directory = TemporaryDirectory::new();
    write(
        ".hemtt/project.toml",
        "name = \"Test\"\nauthor = \"ABE Team\"\nprefix = \"abe\"\n",
    );
    directory
}

/// Run the real binary without a terminal, so it can't wait for an answer
fn license(name: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hemtt"))
        .args(["license", name])
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[sealed_test]
fn every_license_can_be_added() {
    let _directory = project();
    for name in [
        "apl-sa",
        "apl",
        "apl-nd",
        "apache",
        "apache-2.0",
        "gpl",
        "mit",
        "MIT",
        "unlicense",
    ] {
        run(&["license", name]).succeeds();
        let text = read("LICENSE");
        assert!(!text.is_empty(), "{name}");
        assert!(!text.contains("{AUTHOR}"), "{name}: {text}");
        assert!(!text.contains("{YEAR}"), "{name}: {text}");
        fs_err::remove_file("LICENSE").unwrap();
    }
}

#[sealed_test]
fn license_has_the_author_of_the_project() {
    let _directory = project();
    run(&["license", "mit"]).succeeds();
    assert!(read("LICENSE").contains("ABE Team"));
}

#[sealed_test]
fn unknown_license_fails_and_lists_the_names() {
    let _directory = project();
    let output = license("nope");
    assert!(!output.status.success(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("apl-sa"), "{error}");
    assert!(!Path::new("LICENSE").exists());
}

#[sealed_test]
fn existing_license_is_kept_without_a_terminal() {
    let _directory = project();
    write("LICENSE", "keep");
    let output = license("mit");
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(read("LICENSE"), "keep");
}
