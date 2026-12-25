//! What is still known about the directives after preprocessing

#![allow(clippy::unwrap_used)]

use hemtt_common::config::{PDriveOption, PreprocessorOptions};
use hemtt_preprocessor::Processor;
use hemtt_workspace::{Workspace, WorkspacePath, reporting::Processed};

/// Preprocess the first file, the others can be included
fn process(files: &[(&str, &str)]) -> (WorkspacePath, Processed) {
    let workspace = Workspace::builder()
        .memory()
        .finish(None, false, &PDriveOption::Disallow)
        .unwrap();
    for (name, content) in files {
        workspace
            .join(name)
            .unwrap()
            .create_file()
            .unwrap()
            .write_all(content.as_bytes())
            .unwrap();
    }
    let entry = workspace.join(files[0].0).unwrap();
    let processed = Processor::run(&entry, &PreprocessorOptions::default())
        .map_err(|(_, e)| e)
        .unwrap();
    (entry, processed)
}

/// The offset of a word in the output, in characters
fn at(processed: &Processed, word: &str) -> usize {
    let byte = processed.as_str().find(word).unwrap();
    processed.char_index().to_char(byte)
}

fn left_out(processed: &Processed) -> Vec<&str> {
    processed.left_out(0..usize::MAX).map(str::trim).collect()
}

#[test]
fn both_branches() {
    let (_, processed) = process(&[(
        "a.sqf",
        "before;\n#ifdef NOPE\nleft_out;\n#else\nkept;\n#endif\nafter;\n",
    )]);
    let [conditional] = processed.conditionals() else {
        panic!("{:?}", processed.conditionals());
    };
    let branches = conditional
        .branches
        .iter()
        .map(|b| (b.directive.to_string(), b.active, b.output.is_empty()))
        .collect::<Vec<_>>();
    assert_eq!(
        branches,
        [
            ("ifdef".to_string(), false, true),
            ("else".to_string(), true, false)
        ]
    );
    assert_eq!(left_out(&processed), ["left_out;"]);

    let [before, kept, after] = ["before", "kept", "after"].map(|word| at(&processed, word));
    assert!(processed.is_there_with(before, kept));
    assert!(processed.is_there_with(before, after));
    assert!(!processed.is_there_with(kept, after));
    assert!(!processed.is_there_with(kept, before));
}

#[test]
fn nested() {
    let (_, processed) = process(&[(
        "a.sqf",
        "#ifndef A\nouter;\n#if 1 == 1\ninner;\n#endif\n#ifdef B\nx;\n#endif\nlast;\n#endif\n\
         #ifdef C\n#ifdef D\ny;\n#else\nz;\n#endif\n#endif\n",
    )]);
    let [outer, inner] = ["outer", "inner"].map(|word| at(&processed, word));
    assert!(processed.is_there_with(outer, inner));
    assert!(!processed.is_there_with(inner, outer));
    assert!(processed.branch_end(inner) < processed.branch_end(outer));
    // the conditionals in code that is left out were never evaluated
    assert_eq!(processed.conditionals().len(), 4);
    assert_eq!(
        left_out(&processed),
        ["x;", "#ifdef D\ny;\n#else\nz;\n#endif"]
    );
}

#[test]
fn around_an_include() {
    let (_, processed) = process(&[
        ("a.sqf", "#ifndef A\n#include \"b.hpp\"\n#endif\nafter;\n"),
        ("b.hpp", "included;\n#ifdef B\nin_header;\n#endif\n"),
    ]);
    let [included, after] = ["included", "after"].map(|word| at(&processed, word));
    assert!(!processed.is_there_with(included, after));
    assert_eq!(left_out(&processed), ["in_header;"]);
}

#[test]
fn offsets_after_wide_characters() {
    let (_, processed) = process(&[(
        "a.sqf",
        "a = \"日本語 ð 🍌\";\n#ifndef A\nb = \"🍌\";\n#endif\nc;\n#ifdef A\nd = \"ð\";\n#endif\n",
    )]);
    let span = processed.conditionals()[0].branches[0].output.clone();
    assert_eq!(processed.extract(&span).trim(), "b = \"🍌\";");
    assert_eq!(
        processed.lines_of(&(at(&processed, "c;")..at(&processed, "c;") + 1)),
        "c;"
    );
    assert_eq!(left_out(&processed), ["d = \"ð\";"]);
}

#[test]
fn words_that_were_left_out() {
    let (_, processed) = process(&[("a.sqf", "#ifdef A\nSleep 1; // comment\n#endif\nkept;\n")]);
    let all = 0..usize::MAX;
    assert!(processed.left_out_has(all.clone(), &["sleep"]));
    assert!(!processed.left_out_has(all.clone(), &["comment"]));
    assert!(!processed.left_out_has(all, &["kept", "slee"]));
    assert!(!processed.left_out_has(at(&processed, "kept") + 1..usize::MAX, &["sleep"]));
}

#[test]
fn directives_in_a_file() {
    let source = "a;\n#define B\nc;\n";
    let (file, processed) = process(&[("a.sqf", source)]);
    let define = source.find("define").unwrap();
    assert!(processed.has_directive(&file, &(0..source.len())));
    assert!(!processed.has_directive(&file, &(0..define)));
    assert!(!processed.has_directive(&file, &(define + 1..source.len())));
}

#[test]
fn ignored_variables() {
    let (_, processed) = process(&[(
        "a.sqf",
        "#pragma hemtt ignore_variables [\"_a\", \"_b2\"] // \"_c\"\n\
         #ifdef NOPE\n#pragma hemtt ignore_variables [\"_d\"]\n#endif\n    #pragma hemtt ignore_variables [\"_e\"]\n_a;",
    )]);
    assert_eq!(processed.ignored_variables(), ["_a", "_b2", "_e"]);
}

/// Where the lint is suppressed, by the words in the file that it is suppressed at
fn suppressed(processed: &Processed, file: &WorkspacePath, words: &[&str]) -> Vec<bool> {
    let source = file.read_to_string().unwrap();
    words
        .iter()
        .map(|word| {
            let offset = source.find(word).unwrap();
            processed
                .suppressions()
                .iter()
                .any(|s| s.covers("sqf", "unused", file, offset))
        })
        .collect()
}

#[test]
fn suppressed_lints() {
    let source = "first;\n#pragma hemtt suppress sqf.unused\nsecond;\nthird;\n\
                  #include \"b.hpp\"\n#pragma hemtt suppress sqf.unused file\nfourth;\n\n#include \"b.hpp\"\nfifth;\n";
    let (file, processed) = process(&[("a.sqf", source), ("b.hpp", "header;\n")]);
    assert_eq!(
        suppressed(
            &processed,
            &file,
            &["first", "second", "third", "fourth", "fifth"]
        ),
        [false, true, false, true, true]
    );
    let header = file.parent().join("b.hpp").unwrap();
    assert_eq!(suppressed(&processed, &header, &["header"]), [false]);
    assert!(!processed.suppressions().iter().any(|s| s.covers(
        "config",
        "unused",
        &file,
        source.len()
    )));
}

#[test]
fn suppressed_in_includes() {
    let (file, processed) = process(&[
        (
            "a.sqf",
            "first;\n#pragma hemtt suppress sqf.unused config\n#include \"b.hpp\"\nlast;\n",
        ),
        ("b.hpp", "header;\n#include \"c.hpp\"\n"),
        ("c.hpp", "nested;\n"),
    ]);
    assert_eq!(
        suppressed(&processed, &file, &["first", "last"]),
        [false, true]
    );
    for (name, word) in [("b.hpp", "header"), ("c.hpp", "nested")] {
        let header = file.parent().join(name).unwrap();
        assert_eq!(suppressed(&processed, &header, &[word]), [true], "{name}");
    }
}

#[test]
fn macros_are_found_by_output() {
    let (_, processed) = process(&[(
        "a.sqf",
        "#define INNER x\n#define OUTER INNER + 1\nplain; OUTER;\n",
    )]);
    let name = |offset| {
        processed
            .expansions
            .get_at(offset)
            .map(|expansion| expansion.macro_name.as_str())
    };
    assert_eq!(name(at(&processed, "plain")), None);
    assert_eq!(name(at(&processed, "x +")), Some("INNER"));
    assert_eq!(name(at(&processed, "+ 1")), Some("OUTER"));
}
