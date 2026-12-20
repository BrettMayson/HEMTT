use hemtt_common::config::InspectorOptions;
use hemtt_sqf::Statements;
use hemtt_workspace::reporting::Processed;

pub use float_ord::FloatOrd as Scalar;
use hemtt_preprocessor::Processor;
use hemtt_sqf::parser::database::Database;
use hemtt_workspace::LayerType;
const ROOT: &str = "tests/inspector/";

macro_rules! inspect {
    ($file:ident) => {
        paste::paste! {
            #[test]
            fn [<$file>]() {
                let (_pro, sqf, _database) = get_statements(stringify!($file.sqf));
                let issues = sqf.issues();
                insta::assert_compact_debug_snapshot!((issues.len(), issues));
            }
        }
    };
}
fn get_statements(file: &str) -> (Processed, Statements, Database) {
    let database = Database::a3(false).with_inspector_config(Some(
        InspectorOptions::default()
            .with_check_function_calls(vec!["*".to_string()])
            .with_header_regex("ace".to_string()),
    ));
    let folder = std::path::PathBuf::from(ROOT);
    let workspace = hemtt_workspace::Workspace::builder()
        .physical(&folder, LayerType::Source)
        .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
        .expect("for test");
    let source = workspace.join(file).expect("for test");
    let processed = Processor::run(
        &source,
        &hemtt_common::config::PreprocessorOptions::default(),
    )
    .expect("for test");
    let statements = hemtt_sqf::parser::run(&database, &processed).expect("for test");
    (processed, statements, database)
}

#[cfg(test)]
mod tests {
    use crate::get_statements;
    use hemtt_sqf::{analyze::inspector::Issue, parser::database::Database};

    #[test]
    pub fn test_fnc_dev_testing() {
        let (_pro, sqf, _database) = get_statements("fnc_dev_testing.sqf");
        let issues = sqf.issues();
        println!("issues: {}, {issues:?}", issues.len());
    }
    inspect!(test_main);
    inspect!(test_optional_args);
    inspect!(test_iteration);
    inspect!(test_variadic);
    inspect!(test_code_usage);
    inspect!(test_variable_usage);
    inspect!(test_variable_narrowing);
    inspect!(fnc_header1);
    inspect!(fnc_header2);
    inspect!(cba_funcs);
    inspect!(test_event_handler_vars);
    inspect!(test_external_functions);
    inspect!(test_private_all);
    inspect!(test_hashmap_object);
    inspect!(test_ace_create_action);
    inspect!(test_is_nil);

    fn issues(code: &str) -> Vec<Issue> {
        check_example(&Database::a3(false), code).expect("for test")
    }

    #[test]
    fn hashmap_keys() {
        for key in ["player", "createHashMap", "group player"] {
            let found = issues(&format!("createHashMap set [{key}, 1];"));
            assert_eq!(found.len(), 1, "{key}: {found:?}");
        }
        for key in [
            "\"a\"",
            "1",
            "true",
            "west",
            "[1]",
            "configFile",
            "{}",
            "xVar",
        ] {
            let found = issues(&format!("createHashMap set [{key}, 1];"));
            assert!(found.is_empty(), "{key}: {found:?}");
        }
    }

    #[test]
    fn positions_or_objects() {
        for code in [
            "(group player) addWaypoint [player, 0];",
            "(group player) addWaypoint [getPosASL player, -1];",
            "player setVehiclePosition [player, [], 0, \"FLY\"];",
            "player setVehiclePosition [getPosATL player, [], 0];",
        ] {
            let found = issues(code);
            assert!(found.is_empty(), "{code}: {found:?}");
        }
        assert_eq!(issues("(group player) addWaypoint [true, 0];").len(), 1);
    }

    #[test]
    #[ignore = "more of a test of the wiki than of hemtt, may break on bad edits to the wiki"]
    pub fn test_wiki_examples() {
        let re = regex::Regex::new(r"(?is)<sqf>(.*?)<\/sqf>").expect("regex");
        let database = Database::a3(false);
        let mut failures = Vec::new();
        for (_name, cmd) in database.wiki().commands().iter() {
            if cmd.groups().contains(&String::from("Broken Commands")) {
                continue;
            }
            if [
                "menuenable",         // example 3 "do not use"
                "local",              // example "do not use"
                "sleep",              // example "do not use"
                "execeditorscript",   // "some old editor command"
                "getobjectargument",  // "some old editor command"
                "evalobjectargument", // "some old editor command"
                "isnull",             // example - creatediaryrecord null
                "buttonaction",       // example
                "privateall",         // example
                "breakwith",          // example
                "try",                // examples calls empty func (nil)
                "throw",
                "catch",
                "createunit",              // example "wrong"
                "tojson",                  // example of an unsupported type
                "setpipviewdistance",      // example passes the wrong type
                "ctrlsetproperty",         // `#{}` hashmaps are not supported yet
                "webrequest",              // `#{}` hashmaps are not supported yet
                "settargetsize",           // need to add alt syntax for emtpy array input
                "add3denconnection",       // example gets "Objects" instead of "Object"
                "attackenabled",           // example uses a behaviour as combat mode
                "campreload",              // example uses a relative position
                "createsimpleobject",      // example fixes the position afterwards
                "getobjectmaterials",      // example of unsupported types
                "getobjecttextures",       // example of unsupported types
                "steamgamerecordingevent", // example has other arguments than the syntax
            ]
            .contains(&cmd.name().to_ascii_lowercase().as_str())
            {
                continue;
            }
            for example in cmd.examples() {
                for cap in re.captures_iter(example) {
                    // gvars get defined in some examples
                    let code = format!("a=1; b=2;\n{}", &cap[1]);
                    match check_example(&database, &code) {
                        Ok(issues) if issues.is_empty() => {}
                        Ok(issues) => {
                            failures.push(format!("{}: {issues:?}\n{}", cmd.name(), &cap[1]));
                        }
                        Err(e) => failures.push(format!("{}: {e}\n{}", cmd.name(), &cap[1])),
                    }
                }
            }
        }
        failures.sort();
        assert!(
            failures.is_empty(),
            "{} failures\n{}",
            failures.len(),
            failures.join("\n\n")
        );
    }

    /// The invalid arguments in an example, unused and undefined variables are expected
    fn check_example(database: &Database, code: &str) -> Result<Vec<Issue>, String> {
        let workspace = hemtt_workspace::Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("for test");
        let source = workspace.join("example.sqf").expect("for test");
        source
            .create_file()
            .expect("for test")
            .write_all(code.as_bytes())
            .expect("for test");
        let processed = hemtt_preprocessor::Processor::run(
            &source,
            &hemtt_common::config::PreprocessorOptions::default(),
        )
        .map_err(|(_, e)| format!("{e:?}"))?;
        let statements =
            hemtt_sqf::parser::run(database, &processed).map_err(|e| format!("{e:?}"))?;
        Ok(statements
            .issues()
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    Issue::InvalidArgs { .. }
                        | Issue::UnexpectedValue(_)
                        | Issue::PositionMismatch(_)
                )
            })
            .cloned()
            .collect())
    }
}
