#![allow(clippy::unwrap_used)]

//! Checks of the models in a project

mod common;

use common::{cba_project, run, write};
use hemtt_p3d::{LOD, P3D};
use sealed_test::prelude::*;

/// A model with one LOD that only has named selections
fn model(selections: &[&str]) -> Vec<u8> {
    let p3d = P3D {
        version: 257,
        lods: vec![LOD {
            version_major: 28,
            version_minor: 256,
            unknown_flags: 0,
            resolution: 1.0,
            type_name: String::new(),
            points: Vec::new(),
            face_normals: Vec::new(),
            faces: Vec::new(),
            taggs: selections
                .iter()
                .map(|name| ((*name).to_string(), Box::default()))
                .collect(),
        }],
    };
    let mut out = Vec::new();
    p3d.write(&mut out).unwrap();
    out
}

#[sealed_test]
fn missing_proxy() {
    let _directory = cba_project();
    write("addons/main/data/wheel.p3d", model(&[]));
    write(
        "addons/main/data/car.p3d",
        model(&[
            r"proxy:\z\tst\addons\main\data\wheel.001",
            r"proxy:z\tst\addons\main\data\wheel.002",
            r"proxy:\z\tst\addons\main\data\weel.001",
            r"proxy:\z\tst\addons\main\data\weel.002",
        ]),
    );
    run(&["check"])
        .prints("BBE11")
        .prints("car.p3d has 1 proxy that does not exist")
        .prints(r"\z\tst\addons\main\data\weel.p3d")
        .succeeds();
}

/// Crew proxies are often paths that don't exist, the game only uses their name
#[sealed_test]
fn proxies_outside_the_project_are_ignored() {
    let _directory = cba_project();
    write(
        "addons/main/data/car.p3d",
        model(&[
            r"proxy:\CA\temp\proxies\kord\gunner.001",
            r"proxy:\a3\data_f\proxies\driver_low01\driver.001",
            "proxy:Driver.01",
            "camo",
        ]),
    );
    run(&["check"]).does_not_print("BBE11").succeeds();
}
