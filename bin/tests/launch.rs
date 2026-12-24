#![allow(clippy::unwrap_used)]

//! `hemtt launch`, up to starting the game

mod common;

use std::path::Path;

use common::{Run, cba_project, read, run, write};
use hemtt_test::directory::TemporaryDirectory;
use sealed_test::prelude::*;

const PROFILES: &str = r#"
[default]
workshop = ["450814997"]
parameters = ["-world=empty"]

[ace]
workshop = ["463939057"]

[extended]
extends = "default"
dlc = ["S.O.G. Prairie Fire"]
mission = "test.VR"
file_patching = false
"#;

/// A project with launch profiles, and an Arma 3 folder in `steamapps` with CBA and ACE
fn project() -> TemporaryDirectory {
    let directory = cba_project();
    write(".hemtt/launch.toml", PROFILES);
    let steamapps = std::env::current_dir().unwrap().join("steamapps");
    let arma = steamapps.join("common/Arma 3");
    fs_err::create_dir_all(&arma).unwrap();
    for id in ["450814997", "463939057"] {
        fs_err::create_dir_all(steamapps.join("workshop/content/107410").join(id)).unwrap();
    }
    // SAFETY: every sealed test runs in its own process
    unsafe { std::env::set_var("HEMTT_ARMA3_PATH", arma) };
    directory
}

/// Launch without starting the game
fn launch(args: &[&str]) -> Run {
    run(&[&["launch", "--dry-run"], args].concat())
}

#[sealed_test]
fn builds_and_loads_the_default_profile() {
    let _directory = project();
    launch(&[])
        .succeeds()
        .prints("Dry run, not launching")
        .prints("450814997")
        .prints("hemttout")
        .prints("-skipIntro")
        .prints("-world=empty")
        .prints("-filePatching")
        .does_not_print("463939057");
    assert!(Path::new(".hemttout/dev/addons/tst_main.pbo").exists());
    assert!(Path::new("steamapps/common/Arma 3/z/tst/addons").exists());
}

#[sealed_test]
fn profiles_are_combined() {
    let _directory = project();
    launch(&["default", "ace", "+ws", "--", "-window"])
        .succeeds()
        .prints("450814997")
        .prints("463939057")
        .prints("-world=empty")
        .prints("-mod=\"ws\"")
        .prints("-window");
    // `default` is only implied without other profiles
    launch(&["ace"])
        .succeeds()
        .prints("463939057")
        .does_not_print("450814997");
    // or when there are only DLCs
    launch(&["+gm"])
        .succeeds()
        .prints("450814997")
        .prints("-mod=\"gm\"");
}

#[sealed_test]
fn profiles_can_extend_others() {
    let _directory = project();
    write(".hemtt/missions/test.VR/mission.sqm", "version=54;\n");
    launch(&["extended"])
        .succeeds()
        .prints("450814997")
        .prints("-world=empty")
        .prints("-mod=\"vn\"")
        .prints("mission.sqm")
        .does_not_print("-filePatching");
}

#[sealed_test]
fn file_patching_can_be_disabled() {
    let _directory = project();
    launch(&["--no-filepatching"])
        .succeeds()
        .does_not_print("-filePatching");
}

#[sealed_test]
fn presets_are_loaded() {
    let _directory = project();
    write(
        ".hemtt/presets/ace.html",
        r#"<a href="https://steamcommunity.com/sharedfiles/filedetails/?id=463939057">ACE</a>
<a href="https://store.steampowered.com/app/1681170">Western Sahara</a>"#,
    );
    write(
        ".hemtt/launch.toml",
        "[default]\npresets = [\"ace\"]\n[missing]\npresets = [\"nope\"]\n",
    );
    launch(&[])
        .succeeds()
        .prints("463939057")
        .prints("-mod=\"ws\"");
    launch(&["missing"]).prints("BCLE1").fails();
}

#[sealed_test]
fn does_not_load_the_published_version_of_itself() {
    let _directory = project();
    write("meta.cpp", "publishedid = 450814997;\n");
    launch(&["default", "ace"])
        .succeeds()
        .prints("Skipping mod 450814997")
        .prints("463939057")
        .does_not_print("content/107410/450814997");
}

#[sealed_test]
fn dry_run_never_starts_multiple_instances() {
    let _directory = project();
    let result = launch(&["--instances", "2"]);
    result.succeeds();
    assert_eq!(result.output.matches("Dry run, not launching").count(), 2);
}

#[sealed_test]
fn quick_launch_needs_a_build() {
    let _directory = project();
    launch(&["--quick"]).prints("BCLE7").fails();
    run(&["dev"]).succeeds();
    launch(&["--quick"])
        .succeeds()
        .prints("Dry run, not launching");
}

#[sealed_test]
fn unknown_profiles_fail_before_building() {
    let _directory = project();
    for profile in ["nope", "@nope", "+nope"] {
        launch(&[profile]).prints("BCLE6").fails();
    }
    assert!(!Path::new(".hemttout/dev").exists());
}

#[sealed_test]
fn ace_arsenal_needs_ace() {
    let _directory = project();
    launch(&["+ace_arsenal"]).prints("BCLE12").fails();
    launch(&["ace", "+ace_arsenal"])
        .succeeds()
        .prints("Arsenal.VR");
}

#[sealed_test]
fn missing_files_fail() {
    let _directory = project();
    let absolute = std::env::current_dir().unwrap().join("test.VR");
    write(
        ".hemtt/launch.toml",
        format!(
            "[workshop]\nworkshop = [\"1\"]\n[pointer]\nworkshop = [\"nope:@mod\"]\n[mission]\nmission = \"nope.VR\"\n[absolute]\nmission = '{}'\n",
            absolute.display()
        ),
    );
    for (profile, code) in [
        ("workshop", "BCLE3"),
        ("pointer", "BCLE11"),
        ("mission", "BCLE8"),
        ("absolute", "BCLE9"),
    ] {
        launch(&[profile])
            .prints(code)
            .does_not_print("Dry run")
            .fails();
    }

    fs_err::remove_dir_all("steamapps/workshop").unwrap();
    launch(&["mission"]).prints("BCLE2").fails();
}

#[sealed_test]
fn needs_a_mainprefix() {
    let _directory = project();
    write(
        ".hemtt/project.toml",
        read(".hemtt/project.toml").replace("mainprefix = \"z\"\n", ""),
    );
    launch(&[]).prints("BCLE5").fails();
}
