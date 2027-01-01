#![allow(clippy::unwrap_used)]

use hemtt_format::{Error, Indent, Language, format};

const COMMANDS: [&str; 22] = [
    "alive",
    "call",
    "distance",
    "do",
    "exitWith",
    "forEach",
    "hint",
    "if",
    "isNil",
    "log",
    "max",
    "min",
    "params",
    "select",
    "setDamage",
    "setDir",
    "setVectorUp",
    "str",
    "switch",
    "then",
    "units",
    "default",
];

fn is_command(name: &str) -> bool {
    COMMANDS
        .iter()
        .any(|command| command.eq_ignore_ascii_case(name))
}

const SQF: Language = Language::Sqf {
    is_command: &is_command,
};

/// Format a file of `tests`, and check that formatting the result changes nothing
fn file(path: &str, language: Language) -> String {
    let source = fs_err::read_to_string(format!("tests/{path}")).unwrap();
    let formatted = format(&source, language, Indent::Spaces(4)).unwrap();
    assert_eq!(
        format(&formatted, language, Indent::Spaces(4)).unwrap(),
        formatted,
        "formatting it again changes it"
    );
    formatted
}

macro_rules! files {
    ($folder:ident, $extension:literal, $language:expr, $($name:ident),* $(,)?) => {
        paste::paste! {
            $(
                #[test]
                fn [<$folder _ $name>]() {
                    insta::assert_snapshot!(file(
                        concat!(stringify!($folder), "/", stringify!($name), $extension),
                        $language,
                    ));
                }
            )*
        }
    };
}

files!(
    sqf,
    ".sqf",
    SQF,
    align,
    arrays,
    braces,
    cba,
    comments,
    continuation,
    directives,
    hash,
    if_and,
    macros,
    messy,
    preserve_lines,
    sameline,
    switch,
);

files!(
    config,
    ".hpp",
    Language::Config,
    array,
    eject,
    ifdef,
    macro_hash,
    macro_sqf,
    math,
    messy,
    numbers,
    quotes,
);

fn sqf(source: &str) -> Result<String, Error> {
    format(source, SQF, Indent::Spaces(4))
}

#[test]
fn tabs() {
    let source = "if (_a) then {\n    if (_b) then {\n        hint \"a\";\n    };\n};\n";
    let tabs = format(source, SQF, Indent::Tab).unwrap();
    assert_eq!(
        tabs,
        "if (_a) then {\n\tif (_b) then {\n\t\thint \"a\";\n\t};\n};\n"
    );
    assert_eq!(sqf(&tabs).unwrap(), source);
}

#[test]
fn windows_line_endings_are_kept() {
    assert_eq!(sqf("_a=1;\r\n_b=2;\r\n").unwrap(), "_a = 1;\r\n_b = 2;\r\n");
}

#[test]
fn ends_with_one_new_line() {
    assert_eq!(sqf("_a = 1;").unwrap(), "_a = 1;\n");
    assert_eq!(sqf("_a = 1;\n\n\n").unwrap(), "_a = 1;\n");
    assert_eq!(sqf("").unwrap(), "");
}

#[test]
fn strings_are_not_changed() {
    let source = "_a = \"a  ,b\n   c  \"\"d\"\"  \" + 'e  ''f''  ,g';\n";
    assert_eq!(sqf(source).unwrap(), source);
}

#[test]
fn more_closed_than_opened() {
    assert_eq!(sqf("};\n}\n_a = 1;\n").unwrap(), "};\n}\n_a = 1;\n");
}

#[test]
fn does_not_end() {
    for source in ["_a = 1;\n_b = \"a;\n", "_a = 1;\n_b = /* a;\n"] {
        let Err(Error::Syntax { at, .. }) = sqf(source) else {
            panic!("{source} can't be formatted");
        };
        assert_eq!(at, 13);
    }
}

#[test]
fn languages() {
    let language = |name| Language::from_filename(name, &is_command);
    assert!(matches!(language("fnc_a.SQF"), Some(Language::Sqf { .. })));
    assert!(matches!(language("config.cpp"), Some(Language::Config)));
    assert!(language("model.p3d").is_none());
    assert!(language("sqf").is_none());
}
