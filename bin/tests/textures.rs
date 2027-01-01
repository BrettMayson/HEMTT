#![allow(clippy::unwrap_used)]

//! Checks of the textures in a project

mod common;

use common::{cba_project, run, write};
use hemtt_p3d::{Face, LOD, P3D, Vertex};
use sealed_test::prelude::*;

/// The start of a texture, up to the size
fn texture(width: u16, height: u16) -> Vec<u8> {
    let mut paa = vec![0x01, 0xFF];
    paa.extend(b"GGATCGVA");
    paa.extend(4u32.to_le_bytes());
    paa.extend([0xFF; 4]);
    paa.extend([0, 0]);
    paa.extend((width | 0x8000).to_le_bytes());
    paa.extend(height.to_le_bytes());
    paa
}

fn model(texture: &str) -> Vec<u8> {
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
            faces: vec![Face {
                vertices: (0..3).map(|_| Vertex::default()).collect(),
                texture: texture.to_string(),
                ..Default::default()
            }],
            taggs: Vec::new(),
        }],
    };
    let mut out = Vec::new();
    p3d.write(&mut out).unwrap();
    out
}

#[sealed_test]
fn size_of_textures_in_models() {
    let _directory = cba_project();
    write("addons/main/data/odd_co.paa", texture(1000, 512));
    write("addons/main/data/good_co.paa", texture(2048, 512));
    write(
        "addons/main/data/odd.p3d",
        model(r"z\tst\addons\main\data\odd_co.paa"),
    );
    write(
        "addons/main/data/good.p3d",
        model(r"z\tst\addons\main\data\good_co.paa"),
    );
    let result = run(&["check"]);
    result
        .prints("odd.p3d uses 1 texture with a size that is not a power of two")
        .prints(r"z\tst\addons\main\data\odd_co.paa (1000x512)")
        .succeeds();
    assert_eq!(result.output.matches("BBE12").count(), 1);
}

#[sealed_test]
fn size_of_textures_in_materials() {
    let _directory = cba_project();
    write("addons/main/data/box_nohq.paa", texture(512, 700));
    write("addons/main/data/box_smdi.paa", texture(512, 512));
    write(
        "addons/main/data/box.rvmat",
        r#"
PixelShaderID = "Super";
class Stage1 {
    texture = "z\tst\addons\main\data\box_nohq.paa";
};
class Stage5 {
    texture = "z\tst\addons\main\data\box_smdi.paa";
};
"#,
    );
    let result = run(&["check"]);
    result.prints("512x700").prints("resize it to 512x512");
    assert_eq!(result.output.matches("[L-C26]").count(), 1);
}

#[sealed_test]
fn size_of_textures_in_configs() {
    let _directory = cba_project();
    write("addons/main/data/odd_co.paa", texture(1000, 1000));
    write(
        "addons/main/CfgVehicles.hpp",
        r#"
class CfgVehicles {
    class tst_box {
        hiddenSelectionsTextures[] = {"\z\tst\addons\main\data\odd_co.paa"};
        picture = "\z\tst\addons\main\data\odd_co.paa";
        texture = "\z\tst\addons\main\data\odd_co.paa";
    };
};
"#,
    );
    let config = common::read("addons/main/config.cpp");
    write(
        "addons/main/config.cpp",
        format!("{config}\n#include \"CfgVehicles.hpp\"\n"),
    );
    let result = run(&["check"]);
    result.prints("1000x1000").prints("resize it to 1024x1024");
    assert_eq!(result.output.matches("[L-C26]").count(), 1);
}
