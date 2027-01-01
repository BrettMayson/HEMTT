//! Checking one preprocessed SQF file.
//!
//! Shared so the CLI and the language server cannot disagree about what a
//! file's diagnostics are. They repeatedly have - see #1308 and #1309, both
//! of which were a rule applied in one copy of this pipeline and not the
//! other.

use std::sync::Arc;

use hemtt_common::config::ProjectConfig;
use hemtt_workspace::{
    addons::Addon,
    lint::LintManager,
    reporting::{Codes, Processed},
};

use crate::{
    Statements,
    analyze::{LintData, SqfReport, analyze, analyze_toml, inspector::Issue},
    parser::{ParserError, database::Database},
};

/// The result of checking one preprocessed SQF file.
pub struct Checked {
    /// Every diagnostic for the file: preprocessor warnings, then whatever
    /// parsing or analysis produced.
    pub codes: Codes,
    /// The parsed statements, `None` if the file did not parse.
    pub statements: Option<Statements>,
    /// The analysis report, `None` unless analysis ran.
    pub report: Option<SqfReport>,
}

#[must_use]
/// Check one preprocessed SQF file.
///
/// Callers are left with what genuinely differs between them - the CLI
/// compiles the statements and pushes the report to the addon, the language
/// server turns the codes into LSP diagnostics.
pub fn check(
    processed: &Processed,
    project: Option<&ProjectConfig>,
    addon: &Arc<Addon>,
    path: &hemtt_workspace::WorkspacePath,
    database: Arc<Database>,
    manager: Option<Arc<LintManager<LintData>>>,
) -> Checked {
    let mut checked = check_snippet(processed, project, addon, database, manager);
    if let Some(statements) = &checked.statements {
        let fallback;
        let raw_source =
            if let Some((_, content)) = processed.sources().iter().find(|(p, _)| p == path) {
                content.as_str()
            } else {
                fallback = path.read_to_string().unwrap_or_default();
                fallback.as_str()
            };
        checked.codes.extend(analyze_toml(
            statements, raw_source, path, project, processed,
        ));
    }
    checked
}

#[must_use]
/// Check SQF that is only a part of a file, such as the code in a string of a config.
///
/// Lints for whole files are not run, the file is not SQF.
pub fn check_snippet(
    processed: &Processed,
    project: Option<&ProjectConfig>,
    addon: &Arc<Addon>,
    database: Arc<Database>,
    manager: Option<Arc<LintManager<LintData>>>,
) -> Checked {
    // Preprocessor warnings belong to the file as much as lint codes do
    let mut codes: Codes = processed.warnings().to_vec();
    match crate::parser::run(&database, processed) {
        Ok(statements) => {
            let (lints, report) = analyze(
                &statements,
                project,
                processed,
                addon.clone(),
                database,
                manager,
            );
            codes.extend(lints);
            Checked {
                codes,
                statements: Some(statements),
                report,
            }
        }
        Err(ParserError::ParsingError(errors)) => {
            // CBA settings files use `force` as a statement prefix and never
            // parse; they are not meant to
            if !crate::is_cba_settings(processed.as_str()) {
                codes.extend(errors);
            }
            Checked {
                codes,
                statements: None,
                report: None,
            }
        }
        Err(ParserError::LexingError(errors)) => {
            codes.extend(errors);
            Checked {
                codes,
                statements: None,
                report: None,
            }
        }
    }
}

#[must_use]
/// Check SQF that shares its variables with other code, such as a state of an FSM.
///
/// The other code is not known, so nothing is reported about which variables
/// are defined or used.
pub fn check_fragment(
    processed: &Processed,
    project: Option<&ProjectConfig>,
    addon: &Arc<Addon>,
    database: Arc<Database>,
    manager: Option<Arc<LintManager<LintData>>>,
) -> Checked {
    let mut codes: Codes = processed.warnings().to_vec();
    match crate::parser::run(&database, processed) {
        Ok(mut statements) => {
            statements.issues.retain(|issue| {
                !matches!(
                    issue,
                    Issue::Undefined(..)
                        | Issue::Unused(..)
                        | Issue::Shadowed(..)
                        | Issue::NotPrivate(..)
                )
            });
            let (lints, report) = analyze(
                &statements,
                project,
                processed,
                addon.clone(),
                database,
                manager,
            );
            codes.extend(lints);
            Checked {
                codes,
                statements: Some(statements),
                report,
            }
        }
        Err(ParserError::ParsingError(errors) | ParserError::LexingError(errors)) => {
            codes.extend(errors);
            Checked {
                codes,
                statements: None,
                report: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use hemtt_workspace::{
        Workspace,
        addons::Addon,
        reporting::{Codes, Processed},
    };

    use super::check;
    use crate::parser::database::Database;

    fn processed(contents: &str) -> Processed {
        use std::io::Write;
        let workspace = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("workspace");
        let path = workspace.join("test.sqf").expect("join");
        let mut handle = path.create_file().expect("create");
        handle.write_all(contents.as_bytes()).expect("write");
        drop(handle);
        hemtt_preprocessor::Processor::run(
            &path,
            &hemtt_common::config::PreprocessorOptions::default(),
        )
        .expect("preprocesses")
    }

    fn checked(contents: &str) -> super::Checked {
        check(
            &processed(contents),
            None,
            &Arc::new(Addon::test_addon()),
            &{
                let file = Workspace::builder()
                    .memory()
                    .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
                    .expect("workspace")
                    .join("test.sqf")
                    .expect("join");
                file.create_file().expect("create");
                file
            },
            Arc::new(Database::a3(false)),
            None,
        )
    }

    fn idents(codes: &Codes) -> Vec<&'static str> {
        codes.iter().map(|code| code.ident()).collect()
    }

    /// The CLI reported these and the editor did not, because each side
    /// collected the codes it wanted separately.
    #[test]
    fn preprocessor_warnings_are_included() {
        let checked = checked("#define A 1\n#define A 2\nprivate _x = 1;\n");
        let codes = idents(&checked.codes);
        assert!(codes.contains(&"PW1"), "{codes:?}");
        assert!(checked.statements.is_some());
    }

    /// CBA settings files use `force` as a statement prefix and never parse.
    /// They are not meant to, so nothing is reported.
    #[test]
    fn cba_settings_are_skipped() {
        let checked = checked("force ace_medical_level = 2;\n");
        assert!(checked.codes.is_empty(), "{:?}", idents(&checked.codes));
        assert!(checked.statements.is_none());
    }

    #[test]
    fn a_file_that_does_not_parse_has_no_statements() {
        let checked = checked("private _x = ;\n");
        assert!(checked.statements.is_none());
        assert!(!checked.codes.is_empty());
    }

    #[test]
    fn check_reads_overlay_without_disk_file() {
        let workspace = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("workspace");
        let path = workspace.join("unsaved.sqf").expect("join");
        let sources = hemtt_workspace::SourceDatabase::new();
        let id = sources.file_id(&path);
        sources.set_overlay(id, "private _x = 1;\n", 1);

        let processed = hemtt_preprocessor::Processor::run_with_sources(
            &path,
            &hemtt_common::config::PreprocessorOptions::default(),
            &sources,
        )
        .expect("preprocesses from overlay");

        let checked = check(
            &processed,
            None,
            &Arc::new(Addon::test_addon()),
            &path,
            Arc::new(Database::a3(false)),
            None,
        );
        assert!(checked.statements.is_some());
    }

    #[test]
    fn analyze_toml_reads_overlay_instead_of_disk() {
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs_err::remove_dir_all(&self.0);
            }
        }

        let dir =
            std::env::temp_dir().join(format!("hemtt_sqf_check_overlay_{}", std::process::id()));
        let _cleanup = Cleanup(dir.clone());
        let hemtt_dir = dir.join(".hemtt");
        let lints_dir = hemtt_dir.join("lints");
        fs_err::create_dir_all(&lints_dir).expect("create lints dir");
        fs_err::write(
            hemtt_dir.join("project.toml"),
            "name = \"test\"\nprefix = \"tst\"\n",
        )
        .expect("write project.toml");
        fs_err::write(
            lints_dir.join("forbid.toml"),
            "message = \"forbidden\"\n[sqf.file]\npatterns = [\"FORBIDDEN_TOKEN\"]\n",
        )
        .expect("write toml lint");
        let project =
            hemtt_common::config::ProjectConfig::from_file(&hemtt_dir.join("project.toml"))
                .expect("load project");

        let workspace = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("workspace");
        let path = workspace.join("test.sqf").expect("join");
        {
            use std::io::Write;
            path.create_file()
                .expect("create")
                .write_all(b"private _x = \"clean\";\n")
                .expect("write");
        }

        let sources = hemtt_workspace::SourceDatabase::new();
        let id = sources.file_id(&path);
        sources.set_overlay(id, "private _x = \"FORBIDDEN_TOKEN\";\n", 1);

        let processed = hemtt_preprocessor::Processor::run_with_sources(
            &path,
            &hemtt_common::config::PreprocessorOptions::default(),
            &sources,
        )
        .expect("preprocesses");
        let checked = check(
            &processed,
            Some(&project),
            &Arc::new(Addon::test_addon()),
            &path,
            Arc::new(Database::a3(false)),
            None,
        );
        assert!(
            checked.codes.iter().any(|c| c.message() == "forbidden"),
            "expected TOML lint on overlay content, got: {:?}",
            idents(&checked.codes)
        );
    }

    /// The code that editors fade out because of L-S66
    fn faded(contents: &str) -> Vec<String> {
        checked(contents)
            .codes
            .iter()
            .filter(|code| code.ident() == "L-S66")
            .filter_map(|code| code.diagnostic())
            .flat_map(|diagnostic| diagnostic.unnecessary)
            .map(|label| contents[label.range().clone()].to_string())
            .collect()
    }

    #[test]
    fn fades_all_unreachable_code() {
        assert_eq!(
            faded(
                "{\n    continue;\n    // why\n    { _x } forEach [1];\n    hint \"b\";\n} forEach [1];\nhint \"c\";"
            ),
            ["{ _x } forEach [1];\n    hint \"b\";"]
        );
        // code in the statement that leaves
        assert_eq!(
            faded("if (true) exitWith { hint \"ü\"; 2; };\nx = 1;\ny = { z; };\n"),
            ["x = 1;\ny = { z; };"]
        );
        assert_eq!(faded("throw ';';\nhint 'a'"), ["hint 'a'"]);
        assert_eq!(faded("hint 'a'; throw 1;"), Vec::<String>::new());
    }

    #[test]
    fn fades_macros() {
        assert_eq!(
            faded("#define A(x) hint x\nthrow 1;\nA('b');\nA('c');\n"),
            ["A('b');\nA('c');"]
        );
    }
}
