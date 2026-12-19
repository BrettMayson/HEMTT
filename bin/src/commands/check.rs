use std::path::PathBuf;

use crate::{
    baseline::Baseline,
    commands::global_modules,
    context::Context,
    error::Error,
    executor::Executor,
    modules::{Binarize, Rapifier, pbo::Collapse},
    report::Report,
};

#[derive(clap::Parser)]
/// Checks the project for errors
///
/// `hemtt check` is the quickest way to check your project for errors.
/// All the same checks are run as [`hemtt dev`](./dev.md), but it will not
/// write files to disk, saving time and resources.
///
/// This is ideal for CI/CD pipelines and quick validation during development.
///
/// ## Fixes
///
/// Many reports have a suggestion, shown after `try:`. They can be applied to your files:
///
/// ```bash
/// hemtt check --fix
/// ```
///
/// `--fix` only applies suggestions that do the same as the code they replace, like the case of a command.
/// `--fix-all` applies all that can replace the code. Look at the changes before you keep them, as they might
/// not be what you meant, or do something else in rare cases.
///
/// Code with comments in it is not changed. When there are more errors after applying suggestions, the last changes are undone.
/// What is left is reported as usual. Use it together with `-L` or `--pedantic` to fix more.
///
/// ## Baseline
///
/// A project can have warnings that are not going to be fixed soon. With a baseline, only new ones are shown.
///
/// ```bash
/// hemtt check --baseline-write baseline.json
/// hemtt check --baseline-file baseline.json
/// ```
///
/// Use the same options, such as `--pedantic`, for both. With `--error-on-all`, only what is not in the baseline is an error.
///
/// A warning is recognized by its file, its message and the line of code. Moving the line doesn't matter, changing it does.
/// There is a warning when something in the baseline isn't reported anymore, so it can be updated.
///
/// Errors are always shown, and are never part of a baseline.
pub struct Command {
    #[clap(flatten)]
    pub(crate) check: CheckArgs,

    #[arg(long, value_name = "FILE", conflicts_with = "baseline_file")]
    /// Write all help and warning messages to a file
    ///
    /// Use the file with `--baseline-file` to only show what is new.
    baseline_write: Option<PathBuf>,
    #[arg(long, value_name = "FILE")]
    /// Only show messages that are not in this file
    ///
    /// The file is made with `--baseline-write`.
    baseline_file: Option<PathBuf>,

    #[arg(long, action = clap::ArgAction::SetTrue, conflicts_with = "baseline_write")]
    /// Apply suggestions that do the same as the code they replace
    fix: bool,
    #[arg(long, action = clap::ArgAction::SetTrue, conflicts_with_all = ["fix", "baseline_write"])]
    /// Apply all suggestions, also if they might do something else
    fix_all: bool,

    #[clap(flatten)]
    global: crate::GlobalArgs,
}

#[derive(clap::Args)]
#[allow(clippy::module_name_repetitions)]
pub struct CheckArgs {
    #[arg(long, short = 'p', action = clap::ArgAction::SetTrue)]
    /// Run all lints that are disabled by default (but not explicitly disabled via project config)
    ///
    /// Enables stricter checking for code quality and best practices.
    pedantic: bool,
    #[arg(long, short = 'e', action = clap::ArgAction::SetTrue)]
    /// Treat all help and warning messages as errors
    error_on_all: bool,
    #[arg(long, short = 'L', action = clap::ArgAction::Append)]
    /// Explicit Lints
    ///
    /// Enable specific lints, even ones that are disabled by default or in the project config.
    /// A lint can be given by its code or its name, the same as [`hemtt explain`](./explain.md).
    /// Can be used multiple times.
    /// Example: `hemtt check -L S14 -L unused_external`
    lints: Vec<String>,
}

/// Applying a suggestion can make another one possible
const MAX_PASSES: usize = 10;

/// Execute the check command
///
/// # Errors
/// [`Error`] depending on the modules
pub fn execute(cmd: &Command) -> Result<Report, Error> {
    // Before the checks, so a wrong path is known right away
    let baseline = cmd
        .baseline_file
        .as_deref()
        .map(Baseline::read)
        .transpose()?;

    let mut report = check(cmd)?;
    if let Some(baseline) = &baseline {
        baseline.apply(&mut report);
    }
    if cmd.fix || cmd.fix_all {
        let mut count = 0;
        for _ in 0..MAX_PASSES {
            let applied = crate::fix::apply(&report, cmd.fix_all)?;
            if applied.count() == 0 {
                break;
            }
            let mut fixed = match check(cmd) {
                Ok(fixed) => fixed,
                Err(e) => {
                    applied.undo()?;
                    return Err(e);
                }
            };
            if fixed.errors().len() > report.errors().len() {
                error!("There are more errors after applying suggestions, they were undone");
                applied.undo()?;
                break;
            }
            if let Some(baseline) = &baseline {
                baseline.apply(&mut fixed);
            }
            count += applied.count();
            report = fixed;
        }
        info!("Applied {count} suggestions");
    }
    if let Some(path) = &cmd.baseline_write {
        if report.failed() {
            // The checks stop after an error, so it would not be complete
            error!("The baseline was not written, fix the errors first");
        } else {
            let baseline = Baseline::from_report(&report);
            baseline.write(path)?;
            info!(
                "Wrote a baseline with {} reports to {}",
                baseline.len(),
                path.display()
            );
            return Ok(Report::new());
        }
    }
    Ok(report.with_error_on_all(cmd.check.error_on_all))
}

/// Run the checks, without anything that is done with the report
fn check(cmd: &Command) -> Result<Report, Error> {
    let mut ctx = Context::new(
        Some("check"),
        crate::context::PreservePrevious::Remove,
        true,
    )?;

    if cmd.check.pedantic {
        let runtime = ctx.config().runtime().clone().with_pedantic(true);
        let config = ctx.config().clone().with_runtime(runtime);
        ctx = ctx.with_config(config);
    }

    if !cmd.check.lints.is_empty() {
        let mut idents = Vec::with_capacity(cmd.check.lints.len());
        let mut report = Report::new();
        for query in &cmd.check.lints {
            match crate::commands::explain::find(query) {
                Some(lint) => idents.push(lint.ident.to_string()),
                None => report.push(crate::commands::explain::unknown_lint(query)),
            }
        }
        if report.failed() {
            return Ok(report);
        }
        let runtime = ctx.config().runtime().clone().with_explicit_lints(idents);
        let config = ctx.config().clone().with_runtime(runtime);
        ctx = ctx.with_config(config);
    }

    let mut executor = Executor::new(ctx);
    global_modules(&mut executor);

    executor.collapse(Collapse::Yes);

    executor.add_module(Box::<Rapifier>::default());
    executor.add_module(Box::<Binarize>::new(Binarize::new(true)));

    info!("Running checks");

    executor.init();
    executor.check();
    executor.build(false);

    executor.run()
}
