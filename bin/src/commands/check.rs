use std::path::PathBuf;

use crate::{
    baseline::Baseline,
    commands::global_modules,
    context::Context,
    error::Error,
    executor::Executor,
    modules::{Binarize, Rapifier, pbo::Collapse},
    output::Format,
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
/// ## Output for other programs
///
/// With `--format`, only the report is written to stdout, and everything else goes to stderr.
///
/// ```bash
/// hemtt check --format json
/// hemtt check --format sarif > hemtt.sarif
/// ```
///
/// `json` is made for scripts and [AI agents](../ai-agents.md):
///
/// ```json
/// {
///   "version": 1,
///   "success": true,
///   "errors": 0,
///   "warnings": 0,
///   "helps": 1,
///   "reports": [
///     {
///       "code": "L-S04",
///       "severity": "help",
///       "message": "`foreach` does not match the wiki's case",
///       "file": "addons/main/functions/fnc_heal.sqf",
///       "line": 3,
///       "column": 3,
///       "end_line": 3,
///       "end_column": 10,
///       "label": "non-standard command case",
///       "help": [],
///       "notes": [],
///       "suggestions": ["forEach"],
///       "fix": {
///         "file": "addons/main/functions/fnc_heal.sqf",
///         "line": 3,
///         "column": 3,
///         "end_line": 3,
///         "end_column": 10,
///         "replacement": "forEach"
///       },
///       "related": [],
///       "url": "https://hemtt.dev/lints/sqf.html#command_case"
///     }
///   ]
/// }
/// ```
///
/// `fix` is only there when the code from its `column` to `end_column` can be replaced with `replacement`. `suggestions` are for people, and can be only an example. There is no `file` when a report isn't about one place.
///
/// `sarif` is a [standard format](https://sarifweb.azurewebsites.net/) that other tools can read. On GitHub, it can be shown on pull requests and in the Security tab:
///
/// ```yaml
/// - run: hemtt check --format sarif > hemtt.sarif
/// - uses: github/codeql-action/upload-sarif@v4
///   if: always()
///   with:
///     sarif_file: hemtt.sarif
/// ```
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

    #[arg(long, value_enum, default_value_t)]
    /// How to write the report
    format: Format,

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

    #[clap(flatten)]
    macros: super::MacroArgs,
}

impl Command {
    #[must_use]
    pub const fn format(&self) -> Format {
        self.format
    }
}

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

    let mut ctx = Context::new(
        Some("check"),
        crate::context::PreservePrevious::Remove,
        true,
    )?;

    ctx = cmd.check.macros.apply(ctx);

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

    let mut report = executor.run()?;
    if let Some(baseline) = baseline {
        baseline.apply(&mut report);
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
