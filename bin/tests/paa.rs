#![allow(clippy::unwrap_used, clippy::cast_possible_truncation)]

//! Converting images to PAA, in `hemtt utils paa` and while building

mod common;

use std::{
    io::{Cursor, Read},
    path::Path,
};

use common::{cba_project, files_with_extension, read, run, write};
use hemtt_paa::{MipMap, PaXType, Paa};
use hemtt_pbo::ReadablePbo;
use hemtt_test::directory::TemporaryDirectory;
use sealed_test::prelude::*;

/// An uncompressed DXT1 mipmap, with blocks that a DXT encoder would not choose
fn uncompressed(width: u16, height: u16) -> MipMap {
    let blocks = u32::from(width / 4) * u32::from(height / 4);
    let data: Vec<u8> = (0..blocks)
        .flat_map(|i| {
            let i = (i / 8) as u8;
            [i, 0xF8, 0x1F, i, 0b0001_1011, 0xE4, i, 0x55]
        })
        .collect();
    let mut stream = Vec::new();
    stream.extend(width.to_le_bytes());
    stream.extend(height.to_le_bytes());
    stream.extend(&(data.len() as u32).to_le_bytes()[..3]);
    stream.extend(data);
    MipMap::from_stream(PaXType::DXT1, &mut Cursor::new(stream)).unwrap()
}

fn write_paa(path: &str, mipmaps: Vec<MipMap>) {
    let mut paa = Paa::new(PaXType::DXT1);
    paa.taggs_mut().insert("CGVA".to_string(), vec![1, 2, 3, 4]);
    for mipmap in mipmaps {
        paa.push_mipmap(mipmap);
    }
    let mut buffer = Cursor::new(Vec::new());
    paa.write(&mut buffer).unwrap();
    write(path, buffer.into_inner());
}

fn read_paa(path: &str) -> Paa {
    Paa::read(fs_err::File::open(path).unwrap()).unwrap()
}

/// The decoded pixels of every mipmap
fn pixels(paa: &Paa) -> Vec<Vec<u8>> {
    paa.maps()
        .iter()
        .map(|(map, _)| map.get_image().unwrap().to_rgba8().into_raw())
        .collect()
}

fn size(path: &str) -> u64 {
    fs_err::metadata(path).unwrap().len()
}

/// Save a gradient, so every size and color can be told apart
fn write_image(path: impl AsRef<Path>, width: u32, height: u32, blue: u8) {
    let path = path.as_ref();
    fs_err::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbImage::from_fn(width, height, |x, y| image::Rgb([x as u8, y as u8, blue]))
        .save(path)
        .unwrap();
}

#[sealed_test]
fn compress_makes_files_smaller_without_changing_the_image() {
    let _directory = TemporaryDirectory::new();
    let small = || uncompressed(32, 32);
    write_paa("data/a_co.paa", vec![uncompressed(128, 128), small()]);
    let before = read_paa("data/a_co.paa");
    let before_size = size("data/a_co.paa");

    run(&["utils", "paa", "compress", "data"])
        .succeeds()
        .prints("compressed 1 file(s)");

    let after = read_paa("data/a_co.paa");
    assert!(size("data/a_co.paa") < before_size);
    assert!(after.maps()[0].0.is_compressed());
    assert_eq!(after.maps()[0].0.width(), 128);
    assert!(pixels(&after) == pixels(&before), "the image has changed");
    assert_eq!(after.taggs().get("CGVA"), Some(&vec![1, 2, 3, 4]));

    // Nothing is left to compress
    let bytes = fs_err::read("data/a_co.paa").unwrap();
    run(&["utils", "paa", "compress", "data"])
        .succeeds()
        .prints("compressed 0 file(s)");
    assert_eq!(fs_err::read("data/a_co.paa").unwrap(), bytes);
}

#[sealed_test]
fn compress_dry_run_changes_nothing() {
    let _directory = TemporaryDirectory::new();
    write_paa("data/a_co.paa", vec![uncompressed(128, 128)]);
    let before = fs_err::read("data/a_co.paa").unwrap();
    run(&["utils", "paa", "compress", "--dry-run", "data"])
        .succeeds()
        .prints("Would compress 1 mipmap(s)");
    assert_eq!(fs_err::read("data/a_co.paa").unwrap(), before);
}

#[sealed_test]
fn compress_keeps_broken_files_and_continues() {
    let _directory = TemporaryDirectory::new();
    write("data/broken.paa", "not a paa");
    write_paa("data/valid_co.paa", vec![uncompressed(128, 128)]);
    run(&["utils", "paa", "compress", "data"])
        .succeeds()
        .prints("compressed 1 file(s)");
    assert_eq!(read("data/broken.paa"), "not a paa");
}

#[sealed_test]
fn convert_to_paa_and_back() {
    let _directory = TemporaryDirectory::new();
    write_image("in/a.png", 128, 64, 128);
    run(&["utils", "paa", "convert", "in/a.png", "in/a_co.paa"]).succeeds();
    let paa = read_paa("in/a_co.paa");
    assert_eq!(*paa.format(), PaXType::DXT1);
    assert_eq!(paa.maps().len(), 5);

    run(&["utils", "paa", "convert", "in/a_co.paa", "in/b.png"]).succeeds();
    let image = image::open("in/b.png").unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (128, 64));
    let original = image::open("in/a.png").unwrap().to_rgb8();
    for (a, b) in original.as_raw().iter().zip(image.as_raw()) {
        assert!(a.abs_diff(*b) <= 16, "{a} became {b}");
    }
}

/// A project with images in `addons/main/data`, converted while building
fn image_project(options: &str) -> TemporaryDirectory {
    let directory = cba_project();
    write(
        ".hemtt/project.toml",
        format!(
            "{}\n[hemtt.paa]\nenabled = true\n{options}\n",
            read(".hemtt/project.toml")
        ),
    );
    write_image("addons/main/data/a_co.png", 64, 64, 0);
    directory
}

/// The names and content of the files in the data folder of `tst_main`
fn built_data(command: &str) -> Vec<(String, Vec<u8>)> {
    let path = files_with_extension(format!(".hemttout/{command}"), "pbo")
        .into_iter()
        .find(|p| p.ends_with("tst_main.pbo"))
        .unwrap();
    let mut pbo = ReadablePbo::from(fs_err::File::open(path).unwrap()).unwrap();
    #[allow(clippy::needless_collect)] // reading a file needs the pbo to be mutable
    let names: Vec<_> = pbo
        .files()
        .iter()
        .map(|h| h.filename().to_string())
        .filter(|name| name.starts_with("data"))
        .collect();
    names
        .into_iter()
        .map(|name| {
            let mut data = Vec::new();
            pbo.file(&name)
                .unwrap()
                .unwrap()
                .read_to_end(&mut data)
                .unwrap();
            (name.replace('\\', "/"), data)
        })
        .collect()
}

fn built_file(command: &str, name: &str) -> Option<Vec<u8>> {
    built_data(command)
        .into_iter()
        .find(|(file, _)| file == name)
        .map(|(_, data)| data)
}

#[sealed_test]
fn build_converts_images_and_reuses_them() {
    let _directory = image_project("");
    run(&["build", "--no-bin"])
        .succeeds()
        .prints("Converted 1 images to PAA")
        .does_not_print("cached");
    assert_eq!(built_file("build", "data/a_co.png"), None);
    let first = built_file("build", "data/a_co.paa").unwrap();
    let paa = Paa::read(Cursor::new(&first)).unwrap();
    assert_eq!(paa.maps()[0].0.width(), 64);
    // The project itself is not changed
    assert!(Path::new("addons/main/data/a_co.png").exists());
    assert!(!Path::new("addons/main/data/a_co.paa").exists());

    run(&["build", "--no-bin"])
        .succeeds()
        .prints("Converted 0 images to PAA (1 cached)");
    assert!(built_file("build", "data/a_co.paa").unwrap() == first);

    write_image("addons/main/data/a_co.png", 64, 64, 255);
    run(&["build", "--no-bin"])
        .succeeds()
        .prints("Converted 1 images to PAA")
        .does_not_print("cached");
    assert!(built_file("build", "data/a_co.paa").unwrap() != first);
}

#[sealed_test]
fn build_uses_an_existing_paa() {
    let _directory = image_project("");
    write("addons/main/data/a_co.paa", "made by hand");
    run(&["build", "--no-bin"]).succeeds();
    assert_eq!(
        built_file("build", "data/a_co.paa").unwrap(),
        b"made by hand"
    );
}

#[sealed_test]
fn build_keeps_images_with_sizes_that_are_not_allowed() {
    let _directory = image_project("allow_argb8 = false");
    write_image("addons/main/data/wide_co.png", 100, 30, 0);
    run(&["build", "--no-bin"])
        .succeeds()
        .prints("Converted 1 images to PAA");
    assert!(built_file("build", "data/a_co.paa").is_some());
    assert!(built_file("build", "data/wide_co.png").is_some());
    assert_eq!(built_file("build", "data/wide_co.paa"), None);
}

#[sealed_test]
fn build_does_not_convert_images_by_default() {
    let _directory = cba_project();
    write_image("addons/main/data/a_co.png", 64, 64, 0);
    run(&["build", "--no-bin"]).succeeds();
    assert!(built_file("build", "data/a_co.png").is_some());
    assert_eq!(built_file("build", "data/a_co.paa"), None);
}
