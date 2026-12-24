#![allow(clippy::unwrap_used)]

use std::io::Cursor;

use hemtt_stringtable::{Project, derapify, rapify::rapify};
use hemtt_workspace::WorkspacePath;

#[test]
fn derapify_pass() {
    let stringtable =
        Project::read(WorkspacePath::slim_file("tests/rapify/pass.xml").unwrap()).unwrap();
    // Has 2 languages with unique translations
    let mut buffer = Vec::new();
    rapify(&stringtable).unwrap().write(&mut buffer).unwrap();
    let derap =
        derapify("pass".to_owned(), &mut Cursor::new(buffer)).expect("derapify should succeed");
    let mut out = String::new();
    derap
        .to_writer(&mut out, true)
        .expect("to_writer should succeed");
    insta::assert_snapshot!(out);
}

#[test]
fn derapify_containers() {
    let stringtable =
        Project::read(WorkspacePath::slim_file("tests/rapify/containers.xml").unwrap()).unwrap();
    // Has 2 languages with unique translations
    let mut buffer = Vec::new();
    rapify(&stringtable).unwrap().write(&mut buffer).unwrap();
    let derap = derapify("containers".to_owned(), &mut Cursor::new(buffer))
        .expect("derapify should succeed");
    let mut out = String::new();
    derap
        .to_writer(&mut out, true)
        .expect("to_writer should succeed");
    insta::assert_snapshot!(out);
}

#[test]
fn derapify_broken_counts() {
    for count in [i32::MIN, -1, 1000, i32::MAX] {
        let mut languages = b"BLMX".to_vec();
        languages.extend(count.to_le_bytes());
        let mut keys = b"BLMX".to_vec();
        // One language, one offset, and then the number of keys
        keys.extend(1i32.to_le_bytes());
        keys.extend(b"English\0");
        keys.extend(1i32.to_le_bytes());
        keys.extend(0i32.to_le_bytes());
        keys.extend(count.to_le_bytes());
        for buffer in [languages, keys] {
            let Err(error) = derapify("broken".to_owned(), &mut Cursor::new(buffer)) else {
                panic!("{count} entries should be an error");
            };
            assert!(error.contains("Invalid number of entries"), "{error}");
        }
    }
}

#[test]
fn derapify_without_languages() {
    let mut buffer = b"BLMX".to_vec();
    buffer.extend(0i32.to_le_bytes());
    buffer.extend(0i32.to_le_bytes());
    buffer.extend(1i32.to_le_bytes());
    buffer.extend(b"STR_key\0");
    assert!(derapify("empty".to_owned(), &mut Cursor::new(buffer)).is_ok());
}
