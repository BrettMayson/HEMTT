#![allow(clippy::unwrap_used)]

use hemtt_stringtable::Project;
use hemtt_workspace::WorkspacePath;

#[test]
fn sort_ace_arsenal() {
    let mut stringtable =
        Project::read(WorkspacePath::slim_file("tests/ace_arsenal.xml").unwrap()).unwrap();
    insta::assert_debug_snapshot!(stringtable);

    stringtable.sort();

    insta::assert_debug_snapshot!(stringtable);
}

#[test]
fn sort_comments() {
    let mut stringtable =
        Project::read(WorkspacePath::slim_file("tests/sort/comments.xml").unwrap()).unwrap();
    insta::assert_debug_snapshot!(stringtable);

    stringtable.sort();

    insta::assert_debug_snapshot!(stringtable);

    let mut out = String::new();
    stringtable.to_writer(&mut out, false).unwrap();

    insta::assert_snapshot!(out);
}

#[test]
fn sort_gh822() {
    let mut stringtable =
        Project::read(WorkspacePath::slim_file("tests/sort/gh822.xml").unwrap()).unwrap();
    stringtable.sort();

    insta::assert_debug_snapshot!(stringtable);

    let mut out = String::new();
    stringtable.to_writer(&mut out, false).unwrap();

    insta::assert_snapshot!(out);
}

#[test]
fn sort_containers() {
    let mut stringtable =
        Project::read(WorkspacePath::slim_file("tests/sort/containers.xml").unwrap()).unwrap();
    stringtable.sort();

    insta::assert_debug_snapshot!(stringtable);

    let mut out = String::new();
    stringtable.to_writer(&mut out, false).unwrap();

    insta::assert_snapshot!(out);
}

#[test]
fn sort_tags() {
    let mut stringtable =
        Project::read(WorkspacePath::slim_file("tests/sort/tags.xml").unwrap()).unwrap();
    stringtable.sort();

    insta::assert_debug_snapshot!(stringtable);

    let mut out = String::new();
    stringtable.to_writer(&mut out, false).unwrap();

    insta::assert_snapshot!(out);
}

#[test]
fn sort_pascal_langs() {
    let mut stringtable =
        Project::read(WorkspacePath::slim_file("tests/sort/pascal_langs.xml").unwrap()).unwrap();
    stringtable.sort();

    insta::assert_debug_snapshot!(stringtable);

    let mut out = String::new();
    stringtable.to_writer(&mut out, false).unwrap();

    insta::assert_snapshot!(out);
}

#[test]
fn sort_entities() {
    let mut stringtable =
        Project::read(WorkspacePath::slim_file("tests/sort/entities.xml").unwrap()).unwrap();
    stringtable.sort();

    let mut out = String::new();
    stringtable.to_writer(&mut out, false).unwrap();

    // Entities in text and attribute values are written back unchanged
    let input = fs_err::read_to_string("tests/sort/entities.xml").unwrap();
    for line in input.lines().filter(|l| l.contains('&')) {
        assert!(out.contains(line), "not kept unchanged: {line}\n{out}");
    }

    insta::assert_snapshot!(out);
}
