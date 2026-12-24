#![allow(clippy::unwrap_used)]

//! Lints that use the models or the `model.cfg` files of a project

use std::io::Write;

use hemtt_common::config::{PDriveOption, PreprocessorOptions, ProjectConfig};
use hemtt_p3d::{Face, LOD, P3D, Point, Vertex};
use hemtt_preprocessor::Processor;
use hemtt_workspace::{LayerType, Workspace, WorkspacePath, reporting::WorkspaceFiles};

const ROOT: &str = "tests/models/";

fn lint(file: &str, code: &str) -> String {
    let workspace = hemtt_workspace::Workspace::builder()
        .physical(&std::path::PathBuf::from(ROOT), LayerType::Source)
        .finish(
            Some(ProjectConfig::test_project()),
            false,
            &PDriveOption::Disallow,
        )
        .unwrap();
    lint_file(&workspace.join(file).unwrap(), code)
}

fn lint_file(source: &WorkspacePath, code: &str) -> String {
    let project = ProjectConfig::test_project();
    let processed = Processor::run(source, &PreprocessorOptions::default()).unwrap();
    let files = WorkspaceFiles::new();
    hemtt_config::check::check(&processed, Some(&project))
        .codes
        .iter()
        .filter(|c| c.ident() == code)
        .filter_map(|c| c.diagnostic())
        .map(|d| d.to_string(&files))
        .collect::<Vec<_>>()
        .join("\n")
        .replace('\r', "")
}

#[test]
fn c20_model_config() {
    insta::assert_snapshot!(lint("addons/main/data/model.cfg", "L-C20"));
}

#[test]
fn c12_is_not_for_model_configs() {
    assert_eq!(lint("addons/main/data/model.cfg", "L-C12"), "");
}

/// A LOD with named selections, and a mass for each of its points
fn lod(resolution: f32, selections: &[&str], mass: Option<&[f32]>) -> LOD {
    let mut taggs: Vec<(String, Box<[u8]>)> = selections
        .iter()
        .map(|name| ((*name).to_string(), Box::default()))
        .collect();
    let mut points = Vec::new();
    if let Some(mass) = mass {
        points = mass.iter().map(|_| Point::new()).collect();
        taggs.push((
            "#Mass#".to_string(),
            mass.iter().flat_map(|m| m.to_le_bytes()).collect(),
        ));
    }
    LOD {
        version_major: 28,
        version_minor: 256,
        unknown_flags: 0,
        resolution,
        type_name: String::new(),
        points,
        face_normals: Vec::new(),
        faces: vec![Face {
            vertices: vec![Vertex::default(), Vertex::default(), Vertex::default()],
            ..Face::default()
        }],
        taggs,
    }
}

/// Lint a config in a project with a `box.p3d`
fn lint_with_model(config: &str, model_cfg: Option<&str>, lods: Vec<LOD>, code: &str) -> String {
    let root = Workspace::builder()
        .memory()
        .finish(
            Some(ProjectConfig::test_project()),
            false,
            &PDriveOption::Disallow,
        )
        .unwrap();
    for folder in ["abe", "abe/addons", "abe/addons/main"] {
        root.join(folder).unwrap().create_dir().unwrap();
    }
    let write = |name: &str, content: &[u8]| {
        let path = root.join(format!("abe/addons/main/{name}")).unwrap();
        path.create_file().unwrap().write_all(content).unwrap();
        path
    };
    let mut model = Vec::new();
    P3D { version: 257, lods }.write(&mut model).unwrap();
    write("box.p3d", &model);
    if let Some(model_cfg) = model_cfg {
        write("model.cfg", model_cfg.as_bytes());
    }
    lint_file(&write("config.cpp", config.as_bytes()), code)
}

const VISUAL: f32 = 1.0;
const GEOMETRY: f32 = 1e13;
const MEMORY: f32 = 1e15;

const HIDDEN_SELECTIONS: &str = r#"class CfgVehicles {
    class Base;
    class Box: Base {
        model = "\abe\addons\main\box.p3d";
        hiddenSelections[] = {"Camo", "camo2", "camoo", ""};
    };
    class Box_Red: Box {
        model = "abe\addons\main\box"; // the same model, only reported once
    };
    class Other: Box {
        model = "\a3\other.p3d";
        hiddenSelections[] = {"not_checked"};
    };
    class Unknown_Model: Base {
        hiddenSelections[] = {"not_checked"};
    };
};
"#;

#[test]
fn c21_hidden_selections() {
    let model_cfg = r#"class CfgModels {
    class Default { sections[] = {}; };
    class Base: Default { sections[] = {"camo"}; };
    class box: Default { sectionsInherit = "Base"; };
};"#;
    insta::assert_snapshot!(lint_with_model(
        HIDDEN_SELECTIONS,
        Some(model_cfg),
        vec![lod(VISUAL, &["camo", "Camo2"], None)],
        "L-C21"
    ));
}

/// The sections are not known, but the selections of the model are
#[test]
fn c21_hidden_selections_external_model_class() {
    let model_cfg = "class CfgModels { class External; class box: External {}; };";
    for model_cfg in [Some(model_cfg), None] {
        let out = lint_with_model(
            HIDDEN_SELECTIONS,
            model_cfg,
            vec![lod(VISUAL, &["camo", "camo2"], None)],
            "L-C21",
        );
        assert_eq!(out.matches("L-C21").count(), 1, "{out}");
        assert!(out.contains("camoo"), "{out}");
    }
}

/// Used on purpose to hide something
#[test]
fn c21_hidden_selections_empty_model() {
    let mut empty = lod(VISUAL, &[], None);
    empty.faces.clear();
    assert_eq!(
        lint_with_model(HIDDEN_SELECTIONS, None, vec![empty], "L-C21"),
        ""
    );
}

#[test]
fn c22_memory_points() {
    let config = r#"class CfgVehicles {
    class Car_F { class Turrets; };
    class Car: Car_F {
        model = "\abe\addons\main\box.p3d";
        memoryPointsGetInDriver = "pos drver";
        memoryPointsGetInDriverDir = "Pos Driver Dir";
        memoryPointsGetInCargo[] = {"pos cargo", "pos crgo"};
        memoryPointSupply = "";
        class Turrets: Turrets {
            class MainTurret {
                memoryPointGunnerOptics = "gunnervew";
            };
        };
    };
};
"#;
    let lods = vec![
        lod(VISUAL, &["pos drver"], None),
        lod(
            MEMORY,
            &["pos driver", "pos driver dir", "pos cargo", "gunnerview"],
            None,
        ),
    ];
    insta::assert_snapshot!(lint_with_model(config, None, lods, "L-C22"));
    // without a Memory LOD there is nothing to compare with
    assert_eq!(
        lint_with_model(config, None, vec![lod(VISUAL, &[], None)], "L-C22"),
        ""
    );
}

#[test]
fn c23_model_mass() {
    let config = |root: &str| {
        format!(
            r#"class {root} {{
    class Box {{
        model = "\abe\addons\main\box.p3d";
    }};
}};
"#
        )
    };
    let check = |root: &str, lods: Vec<LOD>| lint_with_model(&config(root), None, lods, "L-C23");
    insta::assert_snapshot!(check(
        "CfgVehicles",
        vec![lod(GEOMETRY, &["component01"], Some(&[0.0, 0.0]))]
    ));
    // has mass
    assert_eq!(
        check(
            "CfgVehicles",
            vec![lod(GEOMETRY, &["component01"], Some(&[0.0, 2.5]))]
        ),
        ""
    );
    // no geometry, or an empty one
    assert_eq!(check("CfgVehicles", vec![lod(VISUAL, &[], None)]), "");
    assert_eq!(check("CfgVehicles", vec![lod(GEOMETRY, &[], None)]), "");
    // items don't use it
    assert_eq!(
        check("CfgWeapons", vec![lod(GEOMETRY, &[], Some(&[0.0]))]),
        ""
    );
}
