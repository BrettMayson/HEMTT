#![allow(clippy::unwrap_used)]

use hemtt_stringtable::Project;
use hemtt_workspace::WorkspacePath;

#[test]
fn totals_ace_arsenal() {
    let stringtable =
        Project::read(WorkspacePath::slim_file("tests/ace_arsenal.xml").unwrap()).unwrap();
    insta::assert_debug_snapshot!(stringtable);

    assert_eq!(stringtable.name(), "ACE");

    let arsenal = stringtable.packages().first().unwrap();

    assert_eq!(arsenal.name(), "Arsenal");
    insta::assert_debug_snapshot!(arsenal.totals());
}

#[test]
fn totals_exclude_empty() {
    let stringtable =
        Project::read(WorkspacePath::slim_file("tests/totals_empty.xml").unwrap()).unwrap();
    let totals = stringtable.packages().first().unwrap().totals();

    assert_eq!(totals.total(), 4);
    assert_eq!(totals.english(), 4);
    // "empty" is not translated, "allowed" is empty by design
    assert_eq!(totals.portuguese(), 2);
    // "nested_empty" is not translated, containers are counted the same way
    assert_eq!(totals.german(), 2);
}
