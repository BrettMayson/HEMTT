#![allow(clippy::unwrap_used)]

//! Macros from the command line

use hemtt_common::config::{PDriveOption, PreprocessorOptions};
use hemtt_preprocessor::{Error, Processor, command_line};
use hemtt_workspace::{
    WorkspacePath,
    reporting::{Processed, WorkspaceFiles},
};

fn options(define: &[&str], undefine: &[&str]) -> PreprocessorOptions {
    PreprocessorOptions::default().with_macros(
        define
            .iter()
            .map(|arg| command_line::define(arg).unwrap())
            .collect(),
        undefine
            .iter()
            .map(|arg| command_line::undefine(arg).unwrap())
            .collect(),
    )
}

fn process(
    source: &str,
    options: &PreprocessorOptions,
) -> Result<Processed, (Vec<WorkspacePath>, Error)> {
    let workspace = hemtt_workspace::Workspace::builder()
        .memory()
        .finish(None, false, &PDriveOption::Disallow)
        .unwrap();
    for (name, content) in [
        ("source.hpp", source),
        ("included.hpp", "#ifdef FLAG\nflag from include\n#endif\n"),
    ] {
        workspace
            .join(name)
            .unwrap()
            .create_file()
            .unwrap()
            .write_all(content.as_bytes())
            .unwrap();
    }
    Processor::run(&workspace.join("source.hpp").unwrap(), options)
}

fn output(source: &str, define: &[&str], undefine: &[&str]) -> String {
    process(source, &options(define, undefine))
        .unwrap()
        .as_str()
        .trim()
        .to_string()
}

fn error(source: &str, define: &[&str]) -> String {
    process(source, &options(define, &[]))
        .err()
        .unwrap()
        .1
        .get_code()
        .unwrap()
        .diagnostic()
        .unwrap()
        .to_string(&WorkspaceFiles::new())
}

fn warnings(source: &str, define: &[&str]) -> Vec<String> {
    process(source, &options(define, &[]))
        .unwrap()
        .warnings()
        .iter()
        .map(|w| w.diagnostic().unwrap().to_string(&WorkspaceFiles::new()))
        .collect()
}

#[test]
fn only_defined() {
    let source = "#ifdef FLAG\nyes\n#else\nno\n#endif\n";
    assert_eq!(output(source, &[], &[]), "no");
    assert_eq!(output(source, &["FLAG"], &[]), "yes");
    assert_eq!(
        output("#include \"included.hpp\"\n", &["FLAG"], &[]),
        "flag from include"
    );
}

#[test]
fn values() {
    let source = "a = VALUE;";
    assert_eq!(output(source, &["VALUE=1"], &[]), "a = 1;");
    assert_eq!(output(source, &["VALUE="], &[]), "a = ;");
    assert_eq!(
        output(source, &["VALUE=\"b = c\" == d"], &[]),
        "a = \"b = c\" == d;"
    );
    assert_eq!(
        output(source, &["VALUE=OTHER + 1", "OTHER=2"], &[]),
        "a = 2 + 1;"
    );
    assert_eq!(
        output("#if VALUE > 2\nyes\n#endif", &["VALUE=3"], &[]),
        "yes"
    );
    assert_eq!(
        output("#define A(x) #x\na = A(VALUE);", &["VALUE=1"], &[]),
        "a = \"1\";"
    );
}

/// The same as for a `#define` with only a name
#[test]
fn only_defined_has_no_value() {
    let used = error("a = FLAG;", &["FLAG"]);
    assert!(used.contains("PE11"), "{used}");
    assert!(used.contains("on the command line"), "{used}");
    let condition = error("#if FLAG\n#endif\n", &["FLAG"]);
    assert!(condition.contains("PE7"), "{condition}");
    assert!(condition.contains("on the command line"), "{condition}");
}

#[test]
fn undefine_wins_and_last_define_wins() {
    let source = "a = VALUE;";
    assert_eq!(output(source, &["VALUE=1", "VALUE=2"], &[]), "a = 2;");
    assert_eq!(output(source, &["VALUE=1"], &["VALUE"]), "a = VALUE;");
    // not what the source defines
    assert_eq!(
        output("#define VALUE 3\na = VALUE;", &[], &["VALUE"]),
        "a = 3;"
    );
}

#[test]
fn redefined_in_source() {
    let source = "#define VALUE 2\na = VALUE;";
    assert_eq!(output(source, &["VALUE=1"], &[]), "a = 2;");
    assert_eq!(warnings(source, &[]).len(), 0);
    let warnings_with = warnings(source, &["VALUE=1"]);
    assert_eq!(warnings_with.len(), 1);
    assert!(warnings_with[0].contains("PW1"), "{}", warnings_with[0]);
    assert!(
        warnings_with[0].contains("previously defined on the command line"),
        "{}",
        warnings_with[0]
    );

    let guarded = "#ifndef VALUE\n#define VALUE 2\n#endif\na = VALUE;";
    assert_eq!(output(guarded, &["VALUE=1"], &[]), "a = 1;");
    assert_eq!(warnings(guarded, &["VALUE=1"]).len(), 0);

    let undef = "#undef VALUE\n#define VALUE 2\na = VALUE;";
    assert_eq!(output(undef, &["VALUE=1"], &[]), "a = 2;");
    assert_eq!(warnings(undef, &["VALUE=1"]).len(), 0);
}

#[test]
fn builtins() {
    let source = "#ifdef __A3_DEBUG__\ndebug\n#else\nnormal\n#endif\n";
    for (define, undefine, expected) in [
        (&["__A3_DEBUG__"][..], &[][..], "debug"),
        (&[], &["__A3_DEBUG__"], "normal"),
    ] {
        // it is the same when the game is started with `-debug`
        for debug in [false, true] {
            let options = options(define, undefine).with_debug(debug);
            let processed = process(source, &options).unwrap();
            assert_eq!(processed.as_str().trim(), expected);
            assert!(!processed.uses_debug_macro());
        }
    }

    let value = "#if __A3_DIAG__\nyes\n#else\nno\n#endif\n";
    let runtime = |define| options(define, &[]).with_runtime_macros(true);
    for (define, expected) in [(&[][..], "no"), (&["__A3_DIAG__=1"], "yes")] {
        let processed = process(value, &runtime(define)).unwrap();
        assert_eq!(processed.as_str().trim(), expected);
    }

    assert_eq!(output("__LINE__", &[], &["__LINE__"]), "__LINE__");
    assert_eq!(output("__LINE__", &[], &[]), "1");
}
