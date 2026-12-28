#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use hemtt_common::{
    config::{InspectorOptions, ProjectConfig},
    version::Version,
};
use hemtt_sqf::{
    analyze::{SqfReport, analyze},
    parser::database::Database,
};
use hemtt_workspace::{LayerType, addons::Addon, position::Position, reporting::WorkspaceFiles};

const ROOT: &str = "tests/lints/";

macro_rules! lint {
    ($dir:ident, $ignore_inspector:expr) => {
        paste::paste! {
            #[test]
            fn [<simple_ $dir>]() {
                insta::assert_snapshot!(lint(stringify!($dir), $ignore_inspector).0);
            }
        }
    };
}

lint!(s02_event_handler_case, true);
lint!(s02_event_params, true);
lint!(s02_event_this, false);
lint!(s03_static_typename, true);
lint!(s04_command_case, true);
lint!(s04_macro, false);
lint!(s05_if_assign_emoji, true);
lint!(s05_if_assign, true);
lint!(s05_macro, false);
lint!(s06_find_in_str, true);
lint!(s06_macro, false);
lint!(s07_select_parse_number, true);
lint!(s07_macro, false);
lint!(s08_format_args, true);
lint!(s09_banned_command, true);
lint!(s11_if_not_else, true);
lint!(s12_invalid_args, false);
lint!(s12_virtual_cargo, false);
lint!(s13_undefined, false);
lint!(s14_unused, false);
lint!(s14_maybe_used, false);
lint!(s15_shadowed, false);
lint!(s16_not_private, false);
lint!(s16_macro, false);
lint!(s17_var_all_caps, true);
lint!(s18_in_vehicle_check, true);
lint!(s18_macro, false);
lint!(s19_extra_not, true);
lint!(s20_bool_static_comparison, true);
lint!(s20_macro, false);
lint!(s21_invalid_comparisons, true);
lint!(s22_this_call, true);
lint!(s23_reassign_reserved_variable, true);
lint!(s24_marker_spam, true);
lint!(s25_count_array_comp, false);
lint!(s25_macro, false);
lint!(s26_short_circuit_bool_var, true);
lint!(s27_select_count, true);
lint!(s27_macro, false);
lint!(s28_banned_macros, true);
lint!(s30_configof, true);
lint!(s30_macro, false);
lint!(s32_missing_file, false);
lint!(s33_abs, true);
// lint!(s33_atan2, true);
lint!(s33_ceil, true);
lint!(s33_clamp, true);
lint!(s33_distance, true);
lint!(s33_floor, true);
lint!(s33_linear_conversion, true);
lint!(s33_max, true);
lint!(s33_min, true);
lint!(s33_mod, true);
lint!(s33_pi, true);
lint!(fnc_s34_invalid_return_type, false);
lint!(s35_count_skipable, true);
lint!(s36_global_var_in_local, true);
lint!(s37_calling_user_code, false);
lint!(s38_direct_private, true);
lint!(s39_replaced_functions, true);
lint!(s40_string_concat_in_loop, true);
lint!(s41_foreach_apply, true);
lint!(s42_for_range, true);
lint!(s43_array_setcount, true);
lint!(s44_string_concat_format, true);
lint!(s45_array_append, true);
lint!(s46_is_equal_type, true);
lint!(s47_is_equal_type_any, true);
lint!(s48_is_equal_type_all, true);
lint!(s49_count_type, true);
lint!(s50_count_side, true);
lint!(s51_push_back_unique, true);
lint!(s52_duplicate_case, true);
lint!(s53_select_substring_len, true);
lint!(s54_branch_types_mismatch, false);
lint!(s56_not_short_circuiting, true);
lint!(s57_params_in_loop, true);
lint!(s58_string_local_variable, true);
lint!(s59_exitwith_in_capture, true);
lint!(s60_unknown_value, false);
lint!(s61_number_out_of_range, false);
lint!(s62_impossible_comparison, true);
lint!(s63_argument_required_version, false);
lint!(s64_position_mismatch, false);
lint!(s66_unreachable_code, true);
lint!(s66_conditional, true);
lint!(conditional_code, false);
lint!(pragma_suppress, true);
lint!(s67_self_comparison, true);
lint!(s68_division_by_zero, true);
lint!(s69_endless_loop, true);
lint!(s70_wait_until, true);
lint!(s71_function_length, true);
lint!(s73_remote_exec_code, true);
lint!(s74_local_argument, true);
lint!(s74_local_argument_checked, true);
lint!(s75_cognitive_complexity, true);
lint!(s76_delete_each, true);
lint!(s76_conditional, true);
lint!(s77_code_string_syntax, true);
lint!(s77_code_in_strings, false);
lint!(s78_network_in_loop, true);
lint!(s80_useless_statement, true);

#[test]
fn test_s29_function_undefined() {
    let (_, report) = lint(stringify!(s29_undefined_functions), true);
    let mut functions_defined: Vec<&String> =
        report.functions_defined().iter().map(|(s, _)| s).collect();
    functions_defined.sort();
    let mut functions_used: Vec<(&String, &Position)> = report
        .functions_used()
        .iter()
        .map(|fu| (&fu.0, &fu.1))
        .collect();
    functions_used.sort_by(|a, b| a.0.cmp(b.0));
    insta::assert_compact_debug_snapshot!((functions_defined, functions_used));
}

fn lint(file: &str, ignore_inspector: bool) -> (String, SqfReport) {
    let folder = std::path::PathBuf::from(ROOT);
    let workspace = hemtt_workspace::Workspace::builder()
        .physical(&folder, LayerType::Source)
        .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
        .unwrap();
    let source = workspace.join(format!("{file}.sqf")).unwrap();
    let processed = hemtt_preprocessor::Processor::run(
        &source,
        &hemtt_common::config::PreprocessorOptions::default(),
    )
    .unwrap();
    let database = Arc::new(
        Database::a3(false).with_inspector_config(Some(
            InspectorOptions::default()
                .with_header_regex("ace".to_string())
                .with_check_function_calls(vec!["bis_fnc_".to_string()]),
        )),
    );
    let workspace_files = WorkspaceFiles::new();
    let addon = Addon::test_addon();
    if file.starts_with("s63") || file == "s02_event_params" {
        let config = workspace.join("s63_config.hpp").unwrap();
        let start = config.read_to_string().unwrap().find("MyAddon").unwrap();
        addon.build_data().set_required_version(
            Version::new(2, 0, 0, None),
            config,
            start..start + 7,
        );
    }

    if file.starts_with("s76") {
        let config = workspace.join("s63_config.hpp").unwrap();
        addon
            .build_data()
            .set_required_version(Version::new(2, 18, 0, None), config, 0..1);
    }

    let config_path_full = std::path::PathBuf::from(ROOT).join("project_tests.toml");
    let config = ProjectConfig::from_file(&config_path_full).unwrap();

    match hemtt_sqf::parser::run(&database, &processed) {
        Ok(mut sqf) => {
            if ignore_inspector {
                sqf.testing_clear_issues();
            }
            let (codes, report) = analyze(
                &sqf,
                Some(&config),
                &processed,
                Arc::new(addon),
                database.clone(),
                None,
            );

            (
                {
                    let mut codes = codes
                        .iter()
                        .map(|e| e.diagnostic().unwrap().to_string(&workspace_files))
                        .collect::<Vec<_>>();
                    codes.sort();
                    codes.join("\n").replace('\r', "")
                },
                report.expect("exist"),
            )
        }
        Err(hemtt_sqf::parser::ParserError::ParsingError(e)) => {
            for error in e {
                println!(
                    "{}",
                    error.diagnostic().unwrap().to_string(&workspace_files)
                );
            }
            panic!("failed to parse");
        }
        Err(e) => panic!("{e:?}"),
    }
}
