#![allow(clippy::unwrap_used)]

//! `hemtt docs` on a project

mod common;

use common::{cba_project, read, run, write};
use sealed_test::prelude::*;

fn functions() {
    for (name, public) in [("heal", "Yes"), ("helper", "No")] {
        write(
            format!("addons/main/functions/fnc_{name}.sqf"),
            format!("/*\n * Author: ABE\n * Does {name}.\n *\n * Public: {public}\n */"),
        );
    }
    write("addons/main/functions/fnc_bare.sqf", "true");
}

#[sealed_test]
fn all_functions() {
    let _directory = cba_project();
    functions();
    run(&["docs"]).succeeds();
    let page = read(".hemttout/docs/main.md");
    assert!(page.contains("_main_fnc_heal`\n\nDoes heal."), "{page}");
    assert!(page.contains("_main_fnc_helper`"), "{page}");
    // it has no header
    assert!(!page.contains("bare"), "{page}");
    assert!(read(".hemttout/docs/index.md").contains("[main](main.md)"));
}

#[sealed_test]
fn public_functions() {
    let _directory = cba_project();
    functions();
    run(&["docs", "--public", "--output", "wiki/api"]).succeeds();
    let page = read("wiki/api/main.md");
    assert!(page.contains("_main_fnc_heal`"), "{page}");
    assert!(!page.contains("helper"), "{page}");
}

#[sealed_test]
fn single_page() {
    let _directory = cba_project();
    functions();
    run(&["docs", "--singlepage"]).succeeds();
    let page = read(".hemttout/docs/index.md");
    assert!(page.contains("# Functions of"), "{page}");
    assert!(page.contains("# main"), "{page}");
    assert!(page.contains("_main_fnc_heal`"), "{page}");
    assert!(page.contains("_main_fnc_helper`"), "{page}");
    assert!(!std::path::Path::new(".hemttout/docs/main.md").exists());
}
