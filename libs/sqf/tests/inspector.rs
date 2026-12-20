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

    fn issues(code: &str) -> Vec<Issue> {
        check_example(&Database::a3(false), code).expect("for test")
    }

    fn all_issues(database: &Database, code: &str) -> Vec<Issue> {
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
        .expect("for test");
        let statements = hemtt_sqf::parser::run(database, &processed).expect("for test");
        statements
            .issues()
            .iter()
            .filter(|i| !matches!(i, Issue::NewerUsage(..)))
            .cloned()
            .collect()
    }

    #[test]
    fn private_all_scoping() {
        let db = Database::a3(false);

        // Reading outer local after privateAll -> Undefined
        let found = all_issues(&db, "private _a = 1; call { privateAll; hint str _a; }; _a");
        assert!(
            found
                .iter()
                .any(|i| matches!(i, Issue::Undefined(v, _, false) if v == "_a")),
            "{found:?}"
        );

        // Same-scope var declared before privateAll stays accessible (Arma 3 engine verified)
        let found = all_issues(&db, "call { private _b = 10; privateAll; hint str _b; };");
        assert!(found.is_empty(), "{found:?}");

        // Unary call _this after privateAll -> Undefined; binary call _this -> clean
        let found = all_issues(&db, "call { privateAll; hint str _this; };");
        assert!(
            found
                .iter()
                .any(|i| matches!(i, Issue::Undefined(v, _, false) if v == "_this")),
            "{found:?}"
        );
        let found = all_issues(&db, "[99] call { privateAll; hint str _this; };");
        assert!(found.is_empty(), "{found:?}");

        // Assigning after privateAll (and in child `if`) suppresses NotPrivate,
        // does not widen outer _outer, and isolates reads of outer _outer
        let isolated = r#"
private _outer = 1;
private _fn = {
    privateAll;
    _direct = "inner_only";
    private _inner = 10;
    if (true) then {
        _inner = 20;
        _outer = "str";
        hint str _outer;
    };
    hint (_direct + str _inner + str _this);
};
[42] call _fn;
private _n = _outer + 2;
_n
"#;
        let found = all_issues(&db, isolated);
        assert!(
            !found.iter().any(|i| matches!(i, Issue::NotPrivate(..))),
            "unexpected NotPrivate: {found:?}"
        );
        assert!(
            !found.iter().any(|i| matches!(i, Issue::InvalidArgs { .. })),
            "outer _outer type should not be widened across privateAll: {found:?}"
        );
        let read_outer = r"
private _outer = 1;
call {
    privateAll;
    if (true) then {
        hint str _outer;
    };
};
_outer
";
        let found = all_issues(&db, read_outer);
        assert!(
            found
                .iter()
                .any(|i| matches!(i, Issue::Undefined(v, _, false) if v == "_outer")),
            "{found:?}"
        );
    }

    #[test]
    fn create_hashmap_object() {
        let db = Database::a3(false);

        // Inline, variable-bound, and #base multi-parent declarations
        let valid = r##"
private _getMethod = { _self get "v" };
private _p1 = [["fn1", { _self get "a" }]];
private _p2 = [["fn2", _getMethod]];
private _decl = [
    ["#base", [_p1, _p2]],
    ["#create", { _self set ["v", 7]; }],
    ["getInfo", _getMethod]
];
private _obj = createHashMapObject [_decl];
private _inline = createHashMapObject [[
    ["#create", { _self set ["x", 1]; }],
    ["getX", { _self get "x" }]
]];
hint str [_obj, _inline];
"##;
        let found = all_issues(&db, valid);
        assert!(found.is_empty(), "{found:?}");

        // _self is HashMap in both #create and regular methods
        let bad_self = r##"
createHashMapObject [[
    ["#create", { _self + 1 }],
    ["bad", { _self + 1 }]
]];
"##;
        let invalid_count = all_issues(&db, bad_self)
            .iter()
            .filter(|i| matches!(i, Issue::InvalidArgs { .. }))
            .count();
        assert_eq!(invalid_count, 2);

        // #create reads outer local and constructor args (Arma 3 verified);
        // regular method runs in an isolated non-orphan scope
        let scoping = r##"
private _outer = 42;
private _obj = createHashMapObject [
    [
        ["#create", {
            _self set ["outer", _outer];
            _self set ["arg", _this];
        }],
        ["m", { _self set ["outer", _outer]; }]
    ],
    ["hello"]
];
hint str _obj;
"##;
        let found = all_issues(&db, scoping);
        let undef_count = found
            .iter()
            .filter(|i| matches!(i, Issue::Undefined(v, _, false) if v == "_outer"))
            .count();
        assert_eq!(undef_count, 1, "{found:?}");
    }

    #[test]
    fn ace_create_action_callbacks() {
        let db = Database::a3(false);

        // Indices 7 (inline) and 10 (variable-bound) receive _target, _player, _actionParams
        let valid = r#"
private _modCode = { [_target, _player, _actionParams] };
private _action = [
    "act", "Act", "", {}, { true }, { [] }, [],
    { _target modelToWorld [0, 0, 0]; [_player, _actionParams] },
    2, [], _modCode
] call ace_interact_menu_fnc_createAction;
_action
"#;
        let found = all_issues(&db, valid);
        assert!(found.is_empty(), "{found:?}");

        // Type mismatch at index 7 (_target: Object) and outer-local leak at index 10
        let invalid = r#"
private _outer = 1;
[
    "act", "Act", "", {}, { true }, { [] }, [],
    { _target + 1 },
    2, [],
    { _outer }
] call ace_interact_menu_fnc_createAction;
_outer
"#;
        let found = all_issues(&db, invalid);
        assert_eq!(
            found
                .iter()
                .filter(|i| matches!(i, Issue::InvalidArgs { .. }))
                .count(),
            1,
            "{found:?}"
        );
        assert_eq!(
            found
                .iter()
                .filter(|i| matches!(i, Issue::Undefined(v, _, false) if v == "_outer"))
                .count(),
            1,
            "{found:?}"
        );
    }

    #[test]
    fn is_nil_branch_narrowing() {
        let db = Database::a3(false);
        let count_undef = |code: &str, name: &str| {
            all_issues(&db, code)
                .into_iter()
                .filter(|i| matches!(i, Issue::Undefined(v, _, _) if v == name))
                .count()
        };

        assert_eq!(
            count_undef(
                r#"if (!isNil "_v") then { hint str _v; } else { hint str _v; };"#,
                "_v"
            ),
            1
        );
        assert_eq!(
            count_undef(
                r#"if (isNil "_v") then [{ hint str _v; }, { hint str _v; }];"#,
                "_v"
            ),
            1
        );
        assert_eq!(
            count_undef(
                r#"if (!isNil "_v") exitWith { hint str _v; }; hint str _v;"#,
                "_v"
            ),
            1
        );
        assert_eq!(
            count_undef(
                r#"if (isNil "_v") exitWith { hint str _v; }; hint str _v;"#,
                "_v"
            ),
            1
        );

        for code in [
            r#"if (not isNil "_v") then { hint str _v; };"#,
            r#"!isNil "_v" && { _v == 1 }"#,
            r#"isNil "_v" || { _v == 1 }"#,
            r#"if (!isNil "_a" && !isNil "_b") then { _a + _b };"#,
            r#"if (isNil "_a" || isNil "_b") then {} else { _a + _b };"#,
            r"if (!isNil { _v }) then { hint str _v; };",
        ] {
            let found = all_issues(&db, code);
            assert!(found.is_empty(), "{code}: {found:?}");
        }

        // Already-defined local is NOT clobbered (type preserved, not reported unused)
        let found = all_issues(
            &db,
            r#"private _s = "hi"; if (!isNil "_s") then { private _n = _s + 1; _n };"#,
        );
        assert!(
            found.iter().any(|i| matches!(i, Issue::InvalidArgs { .. })),
            "{found:?}"
        );
        assert!(
            !found
                .iter()
                .any(|i| matches!(i, Issue::Unused(v, _, _) if v == "_s")),
            "{found:?}"
        );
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
