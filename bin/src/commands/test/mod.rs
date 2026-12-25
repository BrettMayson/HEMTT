use std::sync::Arc;

use hemtt_common::config::LaunchOptions;

use crate::{
    context::Context,
    controller::{Controller, Outcome},
    coverage::Coverage,
    error::Error,
    report::Report,
};

use super::{
    JustArgs, dev,
    launch::{LaunchArgs, read_profile},
};

mod error;
mod locate;
mod output;
mod runner;

use self::{
    error::bcte7_no_tests::NoTests,
    runner::{TestFile, TestRunner},
};

#[derive(clap::Parser)]
#[command(verbatim_doc_comment)]
/// Run the project's tests in Arma 3
///
/// `hemtt test` builds your mod with [`hemtt dev`](dev.md), launches Arma 3 with it,
/// and runs the tests defined in your addons, reporting the results back to the terminal.
///
/// This feature is experimental, and requires Arma 3 v2.18 or newer to report
/// the location of failed assertions.
///
/// ## Writing Tests
///
/// Tests are `.sqf` files in an addon's `tests` folder, any folder structure can be used inside it.
/// Each file registers one or more tests with `hemtt_fnc_test`.
///
/// ```sqf,fp=addons/main/tests/math.sqf
/// #include "..\script_component.hpp"
///
/// ["adds numbers", {
///     [1 + 1, 2] call hemtt_fnc_assertEq;
/// }] call hemtt_fnc_test;
///
/// ["spawns a vehicle", {
///     private _vehicle = "B_MRAP_01_F" createVehicle [0, 0, 0];
///     sleep 1;
///     [alive _vehicle, "the vehicle should be alive"] call hemtt_fnc_assert;
///     deleteVehicle _vehicle;
/// }, 10] call hemtt_fnc_test; // Optional timeout in seconds
/// ```
///
/// Tests are named by their addon, file and name, the tests above are
/// `main::math::adds numbers` and `main::math::spawns a vehicle`.
///
/// Each test runs in its own scheduled script, so it can `sleep` and `waitUntil`.
/// Tests run one at a time, in the order they are registered.
///
/// ## Assertions
///
/// | Function                | Arguments                | Passes when               |
/// | ----------------------- | ------------------------ | ------------------------- |
/// | `hemtt_fnc_assert`      | `[condition, message]`   | `condition` is `true`     |
/// | `hemtt_fnc_assertEq`    | `[left, right, message]` | `left isEqualTo right`    |
/// | `hemtt_fnc_assertNotEq` | `[left, right, message]` | `!(left isEqualTo right)` |
/// | `hemtt_fnc_fail`        | `[message]`              | never                     |
///
/// The message is optional. A failed assertion stops the test. Assertions in a script
/// the test spawned can not stop it, but they still fail the test if they fail before it finishes.
///
/// A script error while a test is running also fails the test.
///
/// If Arma stops responding, such as a test freezing it, HEMTT stops the run and closes Arma
/// instead of waiting on the remaining tests. Arma is also closed if it does not start or
/// gets stuck while starting.
///
/// If the first test compared against `3` instead, it would be reported as:
///
/// ```text
/// error[BCTE1]: test `main::math::adds numbers` failed: assertion `left == right` failed
///   ┌─ addons/main/tests/math.sqf:4:5
///   │
/// 4 │     [1 + 1, 3] call hemtt_fnc_assertEq;
///   │     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ left: 2, right: 3
///   │
///   = note:  left: 2
///           right: 3
/// ```
///
/// ## Configuration
///
/// Arma 3 is launched with the `test` launch profile if it exists, otherwise the default profile.
/// Other profiles can be used with `--profile`. See [`hemtt launch`](launch.md) for the options.
///
/// ```toml,fp=.hemtt/launch.toml
/// [test]
/// workshop = [
///     "450814997", # CBA_A3's Workshop ID
/// ]
/// optionals = [
///     "caramel", # optionals/caramel
/// ]
/// ```
///
/// This can also be configured in `.hemtt/project.toml`, under `[hemtt.launch.test]`.
///
/// ### optionals
///
/// Addons in the `optionals` folder are not built or tested, unless they are listed in the launch profile
/// or included with `--optional` or `--all-optionals`.
///
/// ```bash
/// hemtt test -o caramel -o chocolate
/// ```
///
/// ## Coverage
///
/// `--coverage` finds out which lines of your addons the game runs, from starting the game until the last test.
/// It prints the share of each addon, and writes every line to `.hemttout/coverage/lcov.info`,
/// which editors and websites like Codecov can read.
///
/// ```text
/// Addon          Covered  Lines
/// addons/main      81.2%  402/495
/// addons/medical   45.0%  90/200
/// Total            70.7%  492/695
/// ```
///
/// A line counts when a statement starts on it. Test files are not counted.
///
/// The game is only measured while it runs the SQF compiled by HEMTT, which is what `compileScript`, `CfgFunctions`,
/// and the `PREP` of CBA use. Scripts that are compiled from their source, like with `preprocessFileLineNumbers`, are shown as not covered.
/// So are functions with CBA's cache turned off. File patching is turned off for these tests.
///
/// The code is slower with coverage, tests with a tight timeout may need a longer one.
pub struct Command {
    #[arg(verbatim_doc_comment)]
    /// Only run tests whose name contains one of these filters
    ///
    /// ```bash
    /// hemtt test math # main::math::adds numbers
    /// ```
    filters: Vec<String>,

    #[arg(long, action = clap::ArgAction::Append)]
    /// Skip tests whose name contains this filter
    skip: Vec<String>,

    #[arg(long, short, action = clap::ArgAction::Append, verbatim_doc_comment)]
    /// Launch profile to use, defaults to `test` if it exists
    ///
    /// Configured in either:
    /// - `.hemtt/project.toml` under `hemtt.launch`
    /// - `.hemtt/launch.toml`
    profile: Vec<String>,

    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..))]
    /// Seconds a test may run for, unless it sets its own timeout
    timeout: u32,

    #[arg(long, action = clap::ArgAction::SetTrue)]
    /// Find out which lines of the project the tests run
    coverage: bool,

    #[arg(raw = true, verbatim_doc_comment)]
    /// Passthrough additional arguments to Arma 3
    ///
    /// ```bash
    /// hemtt test -- -world=empty
    /// ```
    passthrough: Vec<String>,

    #[clap(flatten)]
    dev: dev::DevArgs,

    #[clap(flatten)]
    binarize: dev::BinarizeArgs,

    #[clap(flatten)]
    just: JustArgs,

    #[clap(flatten)]
    global: crate::GlobalArgs,
}

/// Execute the test command
///
/// # Errors
/// [`Error`] depending on the modules
/// [`Error::Io`] if an IO error occurs in the Arma controller
pub fn execute(cmd: &Command) -> Result<Report, Error> {
    let mut report = Report::new();
    let global = Context::read_global()?;
    let config = Context::read_project()?;
    let mut profiles = cmd.profile.clone();
    if profiles.is_empty() && config.hemtt().launch().contains_key("test") {
        profiles.push(String::from("test"));
    }
    let Some(mut launch) = read_profile(&global, &config, &profiles, &mut report) else {
        return Ok(report);
    };
    launch.set_mission(None);

    let (dev_report, ctx) = build(cmd, &launch)?;
    report.merge(dev_report);
    if report.failed() {
        return Ok(report);
    }

    let files = discover(&ctx)?;
    if files.is_empty() {
        report.push(NoTests::code(false));
        return Ok(report);
    }
    debug!("Found {} test files", files.len());

    let state = ctx.state();
    let coverage = state.try_get::<Coverage>();
    let runner = Arc::new(TestRunner::new(
        files,
        cmd.filters.clone(),
        cmd.skip.clone(),
        cmd.timeout,
        coverage.map(Coverage::markers),
    ));
    let mut controller = Controller::new();
    controller.add_action(Box::new(runner.clone()));
    let mut launch_args = LaunchArgs::for_controller(cmd.passthrough.clone());
    if cmd.coverage {
        // the files on disk have no compiled SQF next to them
        launch_args = launch_args.without_file_patching();
    }
    let (launch_report, outcome) = controller.run(&ctx, &launch_args, &launch)?;
    report.merge(launch_report);
    if outcome == Outcome::NotLaunched {
        return Ok(report);
    }
    report.extend(runner.complete(outcome));
    if let Some(coverage) = coverage {
        if let Some(reached) = runner.reached() {
            coverage.report(&reached)?;
        } else {
            warn!("There is no coverage, the game did not report it");
        }
    }
    Ok(report)
}

/// Build the addons, with only the optionals that were asked for
fn build(cmd: &Command, launch: &LaunchOptions) -> Result<(Report, Context), Error> {
    let mut executor = dev::context(
        &cmd.dev,
        &cmd.binarize,
        &cmd.just,
        launch.optionals(),
        launch.binarize(),
        true,
    )?;
    if cmd.coverage {
        let ctx = executor.ctx();
        ctx.state().set(Coverage::new(ctx.addons()));
    }
    executor.run().map(|report| (report, executor.into_ctx()))
}

/// Find the test files in every built addon
fn discover(ctx: &Context) -> Result<Vec<TestFile>, Error> {
    let mut files = Vec::new();
    for addon in ctx.addons() {
        let tests = ctx.workspace_path().join(addon.folder())?.join("tests")?;
        if !tests.is_dir()? {
            continue;
        }
        let root = format!("{}/", tests.as_str());
        for path in tests.walk_dir()? {
            if !path.is_file()?
                || !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("sqf"))
            {
                continue;
            }
            let Some(relative) = path.as_str().strip_prefix(&root) else {
                continue;
            };
            let stem = relative.rsplit_once('.').map_or(relative, |(stem, _)| stem);
            files.push(TestFile {
                game_path: format!(
                    "\\{}\\tests\\{}",
                    addon.prefix(),
                    relative.replace('/', "\\")
                ),
                display: format!("{}::{}", addon.name(), stem.replace('/', "::")),
                path,
            });
        }
    }
    files.sort_by(|a, b| a.display.cmp(&b.display));
    Ok(files)
}

#[cfg(test)]
pub(super) mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;

    use clap::Parser;
    use hemtt_common::arma::control::{
        fromarma::{self, Failure, ScriptError, StackFrame},
        toarma,
    };
    use hemtt_workspace::reporting::WorkspaceFiles;
    use sealed_test::prelude::*;

    use crate::{
        context::Context,
        controller::{Action, Outcome},
        coverage::Coverage,
    };

    use super::{build, discover, read_profile, runner::TestRunner};

    const MATH: &str = "\\z\\tag\\addons\\main\\tests\\math.sqf";
    const SLOW: &str = "\\z\\tag\\addons\\main\\tests\\nested\\slow.sqf";
    const RUNNER: &str = "Z:\\tmp\\hemtt\\profile\\autotest\\hemtt_test.VR\\init.sqf";

    pub(super) fn dev() -> (hemtt_test::directory::TemporaryDirectory, Context) {
        let directory = hemtt_test::directory::TemporaryDirectory::copy(&std::path::PathBuf::from(
            format!("{}/tests/workspace_test/", env!("CARGO_MANIFEST_DIR")),
        ));
        let cli = crate::Cli::parse_from(["hemtt", "dev"]);
        let Some(crate::Commands::Dev(cmd)) = &cli.command else {
            unreachable!()
        };
        let (report, ctx) = crate::commands::dev::execute(cmd, &[], false).unwrap();
        assert!(!report.failed());
        (directory, ctx)
    }

    fn test(msg: fromarma::Test) -> fromarma::Message {
        fromarma::Message::Test(msg)
    }

    fn frame(file: &str, line: u32, scope: &str, snippet: &str) -> StackFrame {
        StackFrame {
            file: file.to_string(),
            line,
            scope: scope.to_string(),
            snippet: snippet.to_string(),
        }
    }

    fn finished(file: &str, name: &str, timed_out: bool) -> fromarma::Message {
        test(fromarma::Test::Finished {
            file: file.to_string(),
            name: name.to_string(),
            timed_out,
        })
    }

    fn run_of(messages: &[toarma::Message]) -> Option<(String, String)> {
        match messages {
            [toarma::Message::Test(toarma::Test::Run { file, name, .. })] => {
                Some((file.clone(), name.clone()))
            }
            _ => None,
        }
    }

    #[sealed_test]
    fn discovers_and_reports() {
        let (_directory, ctx) = dev();
        let files = discover(&ctx).unwrap();
        assert_eq!(
            files
                .iter()
                .map(|f| (f.display.as_str(), f.game_path.as_str()))
                .collect::<Vec<_>>(),
            vec![("main::math", MATH), ("main::nested::slow", SLOW)]
        );

        let runner = Arc::new(TestRunner::new(
            files,
            Vec::new(),
            vec![String::from("skipped")],
            30,
            None,
        ));
        let out = runner.incoming(&ctx, test(fromarma::Test::Ready));
        assert!(matches!(
            out.as_slice(),
            [toarma::Message::Test(toarma::Test::Load(f))] if f == MATH
        ));
        // Arma may report paths in a different case
        let out = runner.incoming(
            &ctx,
            test(fromarma::Test::Loaded {
                file: MATH.to_lowercase(),
                tests: ["adds", "fails", "errors", "skipped thing"]
                    .map(String::from)
                    .to_vec(),
            }),
        );
        assert!(matches!(
            out.as_slice(),
            [toarma::Message::Test(toarma::Test::Load(f))] if f == SLOW
        ));
        let out = runner.incoming(
            &ctx,
            test(fromarma::Test::Loaded {
                file: SLOW.to_string(),
                tests: vec![String::from("waits")],
            }),
        );
        assert_eq!(run_of(&out), Some((MATH.to_string(), "adds".to_string())));

        let out = runner.incoming(&ctx, finished(MATH, "adds", false));
        assert_eq!(run_of(&out), Some((MATH.to_string(), "fails".to_string())));
        runner.incoming(
            &ctx,
            test(fromarma::Test::Failure(Failure {
                kind: String::from("assertEq"),
                message: String::from("subtraction"),
                left: Some(String::from("0")),
                right: Some(String::from("2")),
                stack: vec![
                    frame(RUNNER, 150, "hemtt_test", "[] call (_this select 0);"),
                    frame(
                        MATH,
                        7,
                        "",
                        "[_value, 2, \"subtraction\"] call hemtt_fnc_assertEq;",
                    ),
                    frame(
                        RUNNER,
                        70,
                        "hemtt_assert",
                        "[\"assertEq\"] call hemtt_test_fnc_fail;",
                    ),
                    frame(RUNNER, 25, "", "\"hemtt_comm\" callExtension [];"),
                ],
            })),
        );
        let out = runner.incoming(&ctx, finished(MATH, "fails", false));
        assert_eq!(run_of(&out), Some((MATH.to_string(), "errors".to_string())));

        runner.incoming(
            &ctx,
            test(fromarma::Test::ScriptError(ScriptError {
                message: String::from("Error Generic error in expression"),
                file: String::from("z\\tag\\addons\\main\\tests\\math.sqf"),
                line: 12,
                snippet: String::from("_value = _value + \"one\";"),
            })),
        );
        let out = runner.incoming(&ctx, finished(MATH, "errors", false));
        assert_eq!(run_of(&out), Some((SLOW.to_string(), "waits".to_string())));
        // a late message for a finished test is ignored
        assert!(
            runner
                .incoming(&ctx, finished(MATH, "errors", false))
                .is_empty()
        );
        assert!(!runner.finished());

        runner.incoming(
            &ctx,
            test(fromarma::Test::Started {
                file: SLOW.to_string(),
                name: String::from("waits"),
                timeout: 5.0,
            }),
        );
        assert!(
            runner
                .incoming(&ctx, finished(SLOW, "waits", true))
                .is_empty()
        );
        assert!(runner.finished());

        let codes = runner.complete(Outcome::Finished);
        assert_eq!(
            codes.iter().map(|c| c.ident()).collect::<Vec<_>>(),
            vec!["BCTE1", "BCTE2", "BCTE3", "BCTE6"]
        );
        let files = WorkspaceFiles::new();
        let render = |i: usize| {
            regex::Regex::new("\u{1b}\\[[0-9;]*m")
                .unwrap()
                .replace_all(&codes[i].diagnostic().unwrap().to_string(&files), "")
                .to_string()
        };

        let assertion = codes[0].diagnostic().unwrap();
        let label = &assertion.labels[0];
        let content = label.file().read_to_string().unwrap();
        assert_eq!(label.file().as_str(), "/addons/main/tests/math.sqf");
        assert_eq!(
            &content[label.range().clone()],
            "[_value, 2, \"subtraction\"] call hemtt_fnc_assertEq"
        );
        let text = render(0);
        assert!(text.contains(
            "test `main::math::fails` failed: assertion `left == right` failed: subtraction"
        ));
        assert!(text.contains("addons/main/tests/math.sqf:7:5"));
        assert!(text.contains(" left: 0"));

        let text = render(1);
        assert!(text.contains("test `main::math::errors` failed: script error"));
        assert!(text.contains("addons/main/tests/math.sqf:12:5"));

        let text = render(2);
        assert!(text.contains("test `main::nested::slow::waits` timed out after 5 seconds"));
        assert!(text.contains("nested/slow.sqf:1:2"), "{text}");

        let text = render(3);
        assert!(text.contains("test result: FAILED. 1 passed; 3 failed"));

        let results = runner.results();
        assert_eq!(results.len(), 4);
    }

    #[sealed_test]
    fn arma_closing_is_reported() {
        let (_directory, ctx) = dev();
        let runner = Arc::new(TestRunner::new(
            discover(&ctx).unwrap(),
            vec![String::from("math")],
            Vec::new(),
            30,
            None,
        ));
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        runner.incoming(
            &ctx,
            test(fromarma::Test::Loaded {
                file: MATH.to_string(),
                tests: vec![String::from("adds"), String::from("fails")],
            }),
        );
        let out = runner.incoming(
            &ctx,
            test(fromarma::Test::Loaded {
                file: SLOW.to_string(),
                tests: vec![String::from("waits")],
            }),
        );
        // `waits` does not match the filter
        assert_eq!(run_of(&out), Some((MATH.to_string(), "adds".to_string())));
        let codes = runner.complete(Outcome::Disconnected);
        assert_eq!(
            codes.iter().map(|c| c.ident()).collect::<Vec<_>>(),
            vec!["BCTE5"]
        );
        let note = codes[0].note().unwrap();
        assert!(note.contains("`main::math::adds` was running"), "{note}");
        assert!(note.contains("1 test did not run"), "{note}");
    }

    #[sealed_test]
    fn no_tests_match() {
        let (_directory, ctx) = dev();
        let runner = Arc::new(TestRunner::new(
            discover(&ctx).unwrap(),
            vec![String::from("nothing")],
            Vec::new(),
            30,
            None,
        ));
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        for file in [MATH, SLOW] {
            runner.incoming(
                &ctx,
                test(fromarma::Test::Loaded {
                    file: file.to_string(),
                    tests: vec![String::from("adds")],
                }),
            );
        }
        assert!(runner.finished());
        let codes = runner.complete(Outcome::Finished);
        assert_eq!(
            codes.iter().map(|c| c.ident()).collect::<Vec<_>>(),
            vec!["BCTE7"]
        );
    }

    #[sealed_test]
    fn reports_coverage() {
        let directory = hemtt_test::directory::TemporaryDirectory::copy(&std::path::PathBuf::from(
            format!("{}/tests/workspace_test/", env!("CARGO_MANIFEST_DIR")),
        ));
        fs_err::create_dir_all("addons/main/functions").unwrap();
        fs_err::write(
            "addons/main/functions/fnc_heal.sqf",
            "params [\"_unit\"];\n\nif (alive _unit) then {\n    _unit setDamage 0;\n};\ntrue\n",
        )
        .unwrap();
        fs_err::write("addons/main/script.sqf", "hint \"a\"; hint \"b\";\n").unwrap();

        let cli = crate::Cli::parse_from(["hemtt", "dev"]);
        let Some(crate::Commands::Dev(cmd)) = &cli.command else {
            unreachable!()
        };
        let mut executor =
            crate::commands::dev::context(&cmd.dev, &cmd.binarize, &cmd.just, &[], false, true)
                .unwrap();
        let ctx = executor.ctx();
        ctx.state().set(Coverage::new(ctx.addons()));
        assert!(!executor.run().unwrap().failed());
        let ctx = executor.into_ctx();
        let state = ctx.state();
        let coverage = state.get::<Coverage>();
        // 4 in the function, 1 in the script, and none in the tests
        assert_eq!(coverage.markers(), 5);

        let runner = Arc::new(TestRunner::new(
            discover(&ctx).unwrap(),
            vec![String::from("adds")],
            Vec::new(),
            30,
            Some(coverage.markers()),
        ));
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        for (file, name) in [(MATH, "adds"), (SLOW, "waits")] {
            runner.incoming(
                &ctx,
                test(fromarma::Test::Loaded {
                    file: file.to_string(),
                    tests: vec![name.to_string()],
                }),
            );
        }
        let out = runner.incoming(&ctx, finished(MATH, "adds", false));
        assert!(matches!(
            out.as_slice(),
            [toarma::Message::Test(toarma::Test::Load(f))] if f == "hemtt_coverage:5"
        ));
        assert!(!runner.finished());
        runner.incoming(
            &ctx,
            test(fromarma::Test::Loaded {
                file: String::from("hemtt_coverage"),
                tests: vec![String::from("0,1,2,3"), String::from("4")],
            }),
        );
        assert!(runner.finished());
        let mut reached = runner.reached().unwrap();
        assert_eq!(reached.len(), 5);

        // everything but the line in the `if`
        let heal = "addons/main/functions/fnc_heal.sqf";
        reached.remove(&coverage.marker(heal, 4).unwrap());
        coverage.report(&reached).unwrap();
        insta::assert_snapshot!(
            "lcov",
            fs_err::read_to_string(crate::coverage::LCOV).unwrap()
        );
        assert!(runner.complete(Outcome::Finished).is_empty());
        drop(directory);
    }

    /// The test files found by `hemtt test` with these arguments
    fn files_with(args: &[&str]) -> Vec<String> {
        let cli = crate::Cli::parse_from(["hemtt", "test"].iter().chain(args));
        let Some(crate::Commands::Test(cmd)) = &cli.command else {
            unreachable!()
        };
        let launch = read_profile(
            &Context::read_global().unwrap(),
            &Context::read_project().unwrap(),
            &[String::from("test")],
            &mut crate::report::Report::new(),
        )
        .unwrap();
        let (report, ctx) = build(cmd, &launch).unwrap();
        assert!(!report.failed());
        discover(&ctx)
            .unwrap()
            .into_iter()
            .map(|f| f.display)
            .collect()
    }

    #[sealed_test]
    fn only_builds_requested_optionals() {
        let _directory =
            hemtt_test::directory::TemporaryDirectory::copy(&std::path::PathBuf::from(format!(
                "{}/tests/workspace_test/",
                env!("CARGO_MANIFEST_DIR")
            )));
        for name in ["configured", "requested", "other"] {
            let folder = format!("optionals/{name}");
            fs_err::create_dir_all(format!("{folder}/tests")).unwrap();
            fs_err::write(
                format!("{folder}/$PBOPREFIX$"),
                format!("z\\tag\\addons\\{name}"),
            )
            .unwrap();
            fs_err::write(
                format!("{folder}/config.cpp"),
                format!(
                    "class CfgPatches {{ class tag_{name} {{ name = \"{name}\"; units[] = {{}}; weapons[] = {{}}; requiredVersion = 2.18; requiredAddons[] = {{\"tag_main\"}}; }}; }};\n"
                ),
            )
            .unwrap();
            fs_err::write(
                format!("{folder}/tests/optional.sqf"),
                "[\"runs\", {}] call hemtt_fnc_test;\n",
            )
            .unwrap();
        }
        let mut project = fs_err::read_to_string(".hemtt/project.toml").unwrap();
        project.push_str("\n[hemtt.launch.test]\noptionals = [\"configured\"]\n");
        fs_err::write(".hemtt/project.toml", project).unwrap();

        let (main, slow) = ("main::math", "main::nested::slow");
        let (configured, requested) = ("configured::optional", "requested::optional");
        assert_eq!(files_with(&[]), [configured, main, slow]);
        assert_eq!(
            files_with(&["-o", "requested"]),
            [configured, main, slow, requested]
        );
        assert_eq!(
            files_with(&["--all-optionals"]),
            [configured, main, slow, "other::optional", requested]
        );
    }
}

#[cfg(test)]
mod hardening_tests {
    #![allow(clippy::unwrap_used)]

    use std::{sync::Arc, time::Duration};

    use hemtt_common::arma::control::{
        fromarma::{self, ScriptError},
        toarma,
    };
    use sealed_test::prelude::*;

    use crate::{
        context::Context,
        controller::{Action, Outcome},
    };

    use super::{discover, runner::TestRunner};

    const MATH: &str = "\\z\\tag\\addons\\main\\tests\\math.sqf";
    const SLOW: &str = "\\z\\tag\\addons\\main\\tests\\nested\\slow.sqf";

    fn dev() -> (hemtt_test::directory::TemporaryDirectory, Context) {
        super::tests::dev()
    }

    fn test(msg: fromarma::Test) -> fromarma::Message {
        fromarma::Message::Test(msg)
    }

    fn error(line: u32) -> fromarma::Message {
        test(fromarma::Test::ScriptError(ScriptError {
            message: String::from("Error Undefined variable in expression: _x"),
            file: String::from("z\\tag\\addons\\main\\tests\\math.sqf"),
            line,
            snippet: String::from("_x"),
        }))
    }

    fn loaded(file: &str, tests: &[&str]) -> fromarma::Message {
        test(fromarma::Test::Loaded {
            file: file.to_string(),
            tests: tests.iter().map(ToString::to_string).collect(),
        })
    }

    fn idents(codes: &[Arc<dyn hemtt_workspace::reporting::Code>]) -> Vec<&str> {
        codes.iter().map(|c| c.ident()).collect()
    }

    fn runner(ctx: &Context) -> Arc<TestRunner> {
        Arc::new(TestRunner::new(
            discover(ctx).unwrap(),
            Vec::new(),
            Vec::new(),
            30,
            None,
        ))
    }

    #[sealed_test]
    fn load_errors_stay_with_their_file() {
        let (_directory, ctx) = dev();
        let runner = runner(&ctx);
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        // the same error many times, and another, while loading math.sqf
        for _ in 0..50 {
            assert!(runner.incoming(&ctx, error(3)).is_empty());
        }
        assert!(runner.incoming(&ctx, error(4)).is_empty());
        // only once math.sqf has loaded does the next file load
        let out = runner.incoming(&ctx, loaded(MATH, &["adds"]));
        assert!(matches!(
            out.as_slice(),
            [toarma::Message::Test(toarma::Test::Load(f))] if f == SLOW
        ));
        runner.incoming(&ctx, loaded(SLOW, &[]));
        runner.incoming(
            &ctx,
            test(fromarma::Test::Finished {
                file: MATH.to_string(),
                name: String::from("adds"),
                timed_out: false,
            }),
        );
        assert!(runner.finished());
        let codes = runner.complete(Outcome::Finished);
        assert_eq!(idents(&codes), vec!["BCTE4", "BCTE4"]);
        assert!(
            codes[0].message().contains("(50 times)"),
            "{}",
            codes[0].message()
        );
        assert!(codes[0].message().contains("main/tests/math.sqf"));
        // the test that registered still ran
        assert_eq!(runner.results().len(), 1);
    }

    #[sealed_test]
    fn repeated_errors_are_reported_once() {
        let (_directory, ctx) = dev();
        let runner = runner(&ctx);
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        runner.incoming(&ctx, loaded(MATH, &["adds"]));
        runner.incoming(&ctx, loaded(SLOW, &[]));
        for _ in 0..1000 {
            runner.incoming(&ctx, error(12));
        }
        for line in 100..150 {
            runner.incoming(&ctx, error(line));
        }
        runner.incoming(
            &ctx,
            test(fromarma::Test::Finished {
                file: MATH.to_string(),
                name: String::from("adds"),
                timed_out: false,
            }),
        );
        let codes = runner.complete(Outcome::Finished);
        let errors = codes.iter().filter(|c| c.ident() == "BCTE2").count();
        assert_eq!(errors, 10, "distinct errors are capped");
        assert_eq!(codes[0].note().as_deref(), Some("occurred 1000 times"));
    }

    #[sealed_test]
    fn frozen_arma_stops_the_run() {
        let (_directory, ctx) = dev();
        let runner = runner(&ctx);
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        runner.incoming(&ctx, loaded(MATH, &["adds", "fails", "errors"]));
        runner.incoming(&ctx, loaded(SLOW, &["waits"]));
        runner.incoming(&ctx, test(fromarma::Test::Alive));
        assert!(runner.outgoing(&ctx).is_empty());
        assert!(!runner.finished());
        runner.age(Duration::from_secs(61));
        assert!(runner.outgoing(&ctx).is_empty(), "nothing more is sent");
        assert!(runner.finished());
        let codes = runner.complete(Outcome::Finished);
        // `adds` was sent, but Arma never started it
        assert_eq!(idents(&codes), vec!["BCTE8"]);
        assert!(codes[0].message().contains("has not responded"));
        assert_eq!(codes[0].note().as_deref(), Some("4 tests did not run"));
    }

    #[sealed_test]
    fn overdue_test_with_no_heartbeat_stops_at_once() {
        let (_directory, ctx) = dev();
        let runner = runner(&ctx);
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        runner.incoming(&ctx, loaded(MATH, &["adds", "fails", "errors"]));
        runner.incoming(&ctx, loaded(SLOW, &["waits"]));
        runner.incoming(
            &ctx,
            test(fromarma::Test::Started {
                file: MATH.to_string(),
                name: String::from("adds"),
                timeout: 30.0,
            }),
        );
        // past the timeout and grace, and no heartbeat for as long
        runner.age(Duration::from_secs(41));
        assert!(
            runner.outgoing(&ctx).is_empty(),
            "the next test is not sent"
        );
        assert!(runner.finished());
        let codes = runner.complete(Outcome::Finished);
        assert_eq!(idents(&codes), vec!["BCTE3", "BCTE8", "BCTE6"]);
        assert!(codes[1].message().contains("while `adds` was running"));
        assert_eq!(codes[1].note().as_deref(), Some("3 tests did not run"));
    }

    #[sealed_test]
    fn tests_that_never_report_stop_the_run() {
        let (_directory, ctx) = dev();
        let runner = runner(&ctx);
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        runner.incoming(&ctx, loaded(MATH, &["adds", "fails", "errors"]));
        runner.incoming(&ctx, loaded(SLOW, &["waits"]));
        // the first stall moves on to the next test
        runner.age(Duration::from_secs(31));
        // Arma is alive, it just did not report on the test
        runner.incoming(&ctx, test(fromarma::Test::Alive));
        let out = runner.outgoing(&ctx);
        assert!(matches!(
            out.as_slice(),
            [toarma::Message::Test(toarma::Test::Run { name, .. })] if name == "fails"
        ));
        // the second in a row stops, while Arma is still alive
        runner.age(Duration::from_secs(31));
        runner.incoming(&ctx, test(fromarma::Test::Alive));
        assert!(runner.outgoing(&ctx).is_empty());
        assert!(runner.finished());
        let codes = runner.complete(Outcome::Finished);
        assert_eq!(idents(&codes), vec!["BCTE3", "BCTE3", "BCTE8", "BCTE6"]);
        assert!(
            codes[2]
                .message()
                .contains("did not report the end of 2 tests")
        );
        assert_eq!(codes[2].note().as_deref(), Some("2 tests did not run"));
    }

    #[sealed_test]
    fn a_test_that_reports_resets_the_stalls() {
        let (_directory, ctx) = dev();
        let runner = runner(&ctx);
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        runner.incoming(&ctx, loaded(MATH, &["adds", "fails", "errors"]));
        runner.incoming(&ctx, loaded(SLOW, &[]));
        runner.age(Duration::from_secs(31));
        runner.incoming(&ctx, test(fromarma::Test::Alive));
        runner.outgoing(&ctx);
        runner.incoming(
            &ctx,
            test(fromarma::Test::Finished {
                file: MATH.to_string(),
                name: String::from("fails"),
                timed_out: false,
            }),
        );
        runner.age(Duration::from_secs(31));
        // Arma is alive, it just did not report on the test
        runner.incoming(&ctx, test(fromarma::Test::Alive));
        let out = runner.outgoing(&ctx);
        assert!(out.is_empty());
        assert!(runner.finished(), "the last test stalled, nothing is left");
        let codes = runner.complete(Outcome::Finished);
        assert!(!idents(&codes).contains(&"BCTE8"), "{:?}", idents(&codes));
    }

    #[sealed_test]
    fn mission_that_never_starts() {
        let (_directory, ctx) = dev();
        let runner = runner(&ctx);
        // the first poll is when Arma connected
        assert!(runner.outgoing(&ctx).is_empty());
        runner.age(Duration::from_secs(5 * 60 + 1));
        assert!(runner.outgoing(&ctx).is_empty());
        assert!(runner.finished());
        let codes = runner.complete(Outcome::Finished);
        assert_eq!(idents(&codes), vec!["BCTE8"]);
        assert!(codes[0].message().contains("did not start"));
    }

    #[sealed_test]
    fn arma_never_connects() {
        let (_directory, ctx) = dev();
        let runner = runner(&ctx);
        let codes = runner.complete(Outcome::NotConnected);
        assert_eq!(idents(&codes), vec!["BCTE8"]);
        assert!(codes[0].message().contains("did not connect"));
    }

    #[sealed_test]
    fn arma_closing_while_loading_keeps_load_errors() {
        let (_directory, ctx) = dev();
        let runner = runner(&ctx);
        runner.incoming(&ctx, test(fromarma::Test::Ready));
        runner.incoming(&ctx, error(3));
        let codes = runner.complete(Outcome::Disconnected);
        assert_eq!(idents(&codes), vec!["BCTE4", "BCTE5"]);
    }
}

#[cfg(test)]
mod cli_tests {
    #![allow(clippy::unwrap_used)]

    use clap::{CommandFactory, Parser};

    #[test]
    fn parses_filters_and_passthrough() {
        crate::Cli::command().debug_assert();
        let cli = crate::Cli::try_parse_from([
            "hemtt",
            "test",
            "math",
            "vehicle",
            "--skip",
            "slow",
            "-p",
            "ace",
            "--timeout",
            "5",
            "--",
            "-world=empty",
        ])
        .unwrap();
        let Some(crate::Commands::Test(cmd)) = cli.command else {
            unreachable!()
        };
        assert_eq!(cmd.filters, vec!["math", "vehicle"]);
        assert_eq!(cmd.skip, vec!["slow"]);
        assert_eq!(cmd.profile, vec!["ace"]);
        assert_eq!(cmd.timeout, 5);
        assert_eq!(cmd.passthrough, vec!["-world=empty"]);
    }
}
