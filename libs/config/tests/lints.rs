#![allow(clippy::unwrap_used)]

use hemtt_common::config::ProjectConfig;
use hemtt_config::ConfigReport;
use hemtt_preprocessor::Processor;
use hemtt_workspace::{LayerType, reporting::WorkspaceFiles};

const ROOT: &str = "tests/lints/";

macro_rules! lint {
    ($dir:ident) => {
        paste::paste! {
            #[test]
            fn [<config_error_ $dir>]() {
                insta::assert_snapshot!(lint(stringify!($dir), None).0);
            }
        }
    };
    ($dir:ident, $filter:expr) => {
        paste::paste! {
            #[test]
            fn [<config_error_ $dir>]() {
                insta::assert_snapshot!(lint(stringify!($dir), Some($filter)).0);
            }
        }
    };
}

lint!(c01_invalid_value);
lint!(c01m_invalid_value_macro);
lint!(c02_duplicate_property_shadow_property);
lint!(c03_duplicate_class);
lint!(c03_duplicate_external);
lint!(c04_missing_parent);
lint!(c05_parent_case);
lint!(c06_unexpected_array);
lint!(c07_expected_array_comment);
lint!(c07_expected_array);
lint!(c08_class_missing_final_brace);
lint!(c08_missing_semicolon);
// c09_magwell_missing_magazine is handled bellow
lint!(c10_class_missing_braces);
lint!(c11_file_type);
lint!(c12_math_could_be_unquoted);
lint!(c13_config_this_call);
lint!(c14_unused_external);
lint!(c14_macro_external);
lint!(c14_conditional_external);
lint!(pragma_suppress);
lint!(c14_many_unused_external);
lint!(c15_cfgpatches_scope);
lint!(c17_extra_semicolon);
lint!(c18_cfgpatches_duplicate_class, "L-C18");
lint!(c19_standard_case);
lint!(c25_material_stages, "L-C25");
lint!(c27_cfgremoteexec_code);

fn lint(file: &str, filter: Option<&str>) -> (String, ConfigReport) {
    let folder = std::path::PathBuf::from(ROOT);
    let workspace = hemtt_workspace::Workspace::builder()
        .physical(&folder, LayerType::Source)
        .finish(
            Some(ProjectConfig::test_project()),
            false,
            &hemtt_common::config::PDriveOption::Disallow,
        )
        .unwrap();
    let source = workspace.join(format!("{file}.hpp")).unwrap();
    let processed = Processor::run(
        &source,
        &hemtt_common::config::PreprocessorOptions::default(),
    )
    .unwrap();
    let config_path_full = std::path::PathBuf::from(ROOT).join("project_tests.toml");
    let test_config = ProjectConfig::from_file(&config_path_full).unwrap();
    let parsed = hemtt_config::parse(Some(&test_config), &processed);
    let workspacefiles = WorkspaceFiles::new();
    match parsed {
        Ok(config) => (
            config
                .codes()
                .iter()
                // a code may deliberately have no diagnostic
                .filter_map(|e| e.diagnostic())
                .filter(|d| d.code != "L-C16")
                .filter(|d| filter.as_ref().is_none_or(|f| d.code.contains(f)))
                .map(|d| d.to_string(&workspacefiles))
                .collect::<Vec<_>>()
                .join("\n")
                .replace('\r', ""),
            config,
        ),
        // Errors may occur, but they should be handled, if one is not a handler should be created
        Err(e) => {
            for e in &e {
                eprintln!("{}", e.diagnostic().unwrap().to_string(&workspacefiles));
            }
            panic!("Error parsing config");
        }
    }
}

#[test]
/// Test `C09_gwell_missing_magazine` - maChecking results from the report (will not create errors directly)
fn test_c09_magwell_missing_magazine() {
    let (_, report) = lint(stringify!(c09_magwell_missing_magazine), None);
    insta::assert_compact_debug_snapshot!(report.magazine_well_info());
}

/// Regression for #1310: C14's summary count is per-run, not per-process.
#[test]
fn regression_1310_c14_count_is_per_run() {
    let first = lint(stringify!(c14_many_unused_external), None).0;
    let second = lint(stringify!(c14_many_unused_external), None).0;
    assert_eq!(first, second);
    assert!(
        first.contains("there are 7 unused external classes"),
        "expected a summary of all 7 unused externals, got:\n{first}"
    );
}

/// Regression for #1310: one config's count must not leak into the next.
#[test]
fn regression_1310_c14_count_not_shared_between_configs() {
    let _ = lint(stringify!(c14_many_unused_external), None);
    let few = lint(stringify!(c14_macro_external), None).0;
    // under the summary threshold, so each is reported individually
    assert!(
        !few.contains("unused external classes"),
        "expected individual diagnostics, got a summary:\n{few}"
    );
    assert_eq!(few.matches("is never used").count(), 3);
}

#[test]
fn test_collect_cfgfunctions() {
    let (_, report) = lint(stringify!(collect_cfgfunctions), None);
    let mut functions_defined: Vec<&String> =
        report.functions_defined().iter().map(|(s, _)| s).collect();
    functions_defined.sort();
    insta::assert_compact_debug_snapshot!(functions_defined);
}

#[test]
fn test_collect_localizations() {
    let (_, report) = lint(stringify!(collect_localizations), None);
    let mut localizations: Vec<&String> = report.localizations().iter().map(|(s, _)| s).collect();
    localizations.sort();
    insta::assert_compact_debug_snapshot!(localizations);
}

#[test]
fn test_collect_quoted_code() {
    let (_, report) = lint(stringify!(collect_quoted_code), None);
    let quoted_code: Vec<(&str, &[String], Option<&str>)> = report
        .quoted_code()
        .iter()
        .map(|code| {
            let processed = code.processed();
            (
                processed.as_str(),
                processed.ignored_variables(),
                code.event(),
            )
        })
        .collect();
    insta::assert_compact_debug_snapshot!(quoted_code);
}

#[test]
fn test_collect_quoted_code_complex() {
    let (_, report) = lint(stringify!(collect_quoted_code_complex), None);
    let quoted_code: Vec<(&str, &[String], Option<&str>)> = report
        .quoted_code()
        .iter()
        .map(|code| {
            let processed = code.processed();
            (
                processed.as_str(),
                processed.ignored_variables(),
                code.event(),
            )
        })
        .collect();
    insta::assert_compact_debug_snapshot!(quoted_code);
}

/// The code is decoded, but what is in it still has to be found in the file
#[test]
fn test_collect_quoted_code_offsets() {
    let (_, report) = lint(stringify!(collect_quoted_code_offsets), None);
    let code: Vec<&str> = report
        .quoted_code()
        .iter()
        .map(|code| code.processed().as_str())
        .collect();
    assert_eq!(
        code,
        [
            r#"hint "first"; systemChat "second"; alpha = 1;"#,
            "hint 'ünïcödé 日本'; bravo = 2;",
            "charlie = 3;\ndelta = \"four\";\necho = 5;",
            "foxtrot = 6",
            "golf",
        ]
    );
    let words = [
        vec!["hint", "first", "systemChat", "second", "alpha"],
        vec!["hint", "bravo"],
        vec!["charlie", "delta", "four", "echo"],
        // what is made by a macro is where the macro is used
        vec![],
        vec!["golf"],
    ];
    for (code, words) in report.quoted_code().iter().zip(words) {
        let processed = code.processed();
        for word in words {
            let byte = processed.as_str().find(word).expect("word is in the code");
            let offset = processed.char_index().to_char(byte);
            let mapping = processed.mapping(offset).expect("mapped");
            let (_, source) = processed.source(mapping.source()).expect("has a source");
            assert!(
                source[mapping.original_start()..].starts_with(word),
                "{word} is at {:?}",
                &source[mapping.original_start()..mapping.original_end()]
            );
        }
        // where an unexpected end is reported
        assert!(processed.mapping(processed.output_chars()).is_some());
    }
    let from_macro = report.quoted_code()[3].processed();
    let mapping = from_macro.mapping(0).expect("mapped");
    assert!(mapping.was_macro());
    assert_eq!(mapping.token().symbol().to_string(), "WRAP");
}
