use clap::CommandFactory;
pub use error::Error;

#[macro_use]
extern crate tracing;

pub mod baseline;
pub mod commands;
pub mod context;
pub mod controller;
pub mod coverage;
pub mod error;
pub mod executor;
pub mod link;
pub mod logging;
pub mod modules;
pub mod output;
mod progress;
pub mod report;
pub mod update;
pub mod utils;

pub const TEXT_EXTENSIONS: [&str; 10] = [
    "sqf", "hpp", "cpp", "rvmat", "ext", "sqm", "fsm", "bikb", "bisurf", "xml",
];

/// Files that are checked for, and can be fixed of, a UTF-8 BOM
///
/// The BOM check and `hemtt utils bom` must use the same list, otherwise the
/// check reports files that the util will never fix
pub const BOM_EXTENSIONS: [&str; 13] = [
    "sqf", "hpp", "cpp", "rvmat", "ext", "sqm", "fsm", "bikb", "bisurf", "xml", "inc", "h", "lip",
];

/// Project folders that are checked for, and fixed of, a UTF-8 BOM
pub const BOM_FOLDERS: [&str; 3] = ["addons", "optionals", "include"];

#[must_use]
/// Should the file at `path` be checked for a UTF-8 BOM
pub fn should_check_bom(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|ext| BOM_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
}

#[derive(clap::Parser)]
#[command(arg_required_else_help = true)]
#[command(version = env!("HEMTT_VERSION"), about, long_about = None)]
#[command(propagate_version = true)]
pub struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    #[clap(flatten)]
    global: GlobalArgs,
}

#[derive(Debug, Clone, clap::Args)]
pub struct GlobalArgs {
    #[arg(global = true, long, short)]
    /// Number of threads, defaults to # of CPUs
    threads: Option<usize>,
    #[arg(global = true, short, action = clap::ArgAction::Count)]
    /// Verbosity level
    verbosity: u8,
    #[arg(global = true, hide = true, long)]
    /// Directory to run in
    dir: Option<String>,
    #[arg(global = true, long, action = clap::ArgAction::SetTrue)]
    no_color: bool,
    #[arg(global = true, long, hide = true, action = clap::ArgAction::SetTrue)]
    exp_bin_cache: bool,
}

#[derive(clap::Subcommand)]
enum Commands {
    Book(commands::book::Command),
    New(commands::new::Command),
    Check(commands::check::Command),
    Dev(commands::dev::Command),
    Docs(commands::docs::Command),
    Doctor(commands::doctor::Command),
    Explain(commands::explain::Command),
    #[clap(alias = "fmt")]
    Format(commands::format::Command),
    Launch(commands::launch::Command),
    License(commands::license::Command),
    Link(commands::link::Command),
    Build(commands::build::Command),
    Clean(commands::clean::Command),
    Keys(commands::keys::Command),
    Release(commands::release::Command),
    Publish(commands::publish::Command),
    #[clap(alias = "ln")]
    Localization(commands::localization::Command),
    Script(commands::script::Command),
    Test(commands::test::Command),
    Utils(commands::utils::Command),
    Value(commands::value::Command),
    Wiki(commands::wiki::Command),
    Manage(commands::manage::Command),
    #[cfg(windows)]
    Photoshoot(commands::photoshoot::Command),
}

/// Run the HEMTT CLI
///
/// # Errors
/// If the command fails
///
/// # Panics
/// If the help text could not be printed
pub fn execute(cli: &Cli) -> Result<(), Error> {
    // check for -v with no command and show version
    if cli.command.is_none() {
        if cli.global.verbosity > 0 {
            println!("{} {}", env!("CARGO_PKG_NAME"), env!("HEMTT_VERSION"));
            return Ok(());
        }
        Cli::command()
            .print_long_help()
            .expect("Failed to print help");
        std::process::exit(1);
    }

    if let Some(dir) = &cli.global.dir {
        std::env::set_current_dir(dir).expect("Failed to set current directory");
    }

    let debug = cfg!(debug_assertions);

    let format = match &cli.command {
        Some(Commands::Check(cmd)) => cmd.format(),
        _ => output::Format::Human,
    };

    let is_simple_command = matches!(
        cli.command,
        Some(
            Commands::Utils(_)
                | Commands::Wiki(_)
                | Commands::New(_)
                | Commands::Book(_)
                | Commands::Clean(_)
                | Commands::License(_)
                | Commands::Manage(_)
                | Commands::Value(_)
                | Commands::Doctor(_)
                | Commands::Explain(_)
                | Commands::Format(_)
        )
    );

    if debug {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
            logging::init(cli.global.verbosity, false, format.is_machine())
                .expect("Failed to initialize logging");
        });
    } else if !matches!(cli.command, Some(Commands::Value(_))) {
        logging::init(
            cli.global.verbosity,
            !is_simple_command,
            format.is_machine(),
        )?;
    }

    // doctor reports the update status itself
    let update_thread = if debug
        || std::env::var("HEMTT_FROM_LAUNCHER").is_ok()
        || matches!(cli.command, Some(Commands::Doctor(_)))
    {
        std::thread::spawn(|| None)
    } else {
        std::thread::spawn(check_for_update)
    };

    trace!("version: {}", env!("HEMTT_VERSION"));
    trace!("platform: {}", std::env::consts::OS);

    trace!("args: {:#?}", std::env::args().collect::<Vec<String>>());

    if let Some(threads) = cli.global.threads {
        debug!("Using custom thread count: {threads}");
        let mut builder = rayon::ThreadPoolBuilder::new().num_threads(threads);
        if threads == 1 {
            // helps with profiling to just use the main thread
            builder = builder.use_current_thread();
        }
        if let Err(e) = builder.build_global() {
            error!("Failed to initialize thread pool: {e}");
        }
    }

    let report = match cli.command.as_ref().expect("Handled above") {
        Commands::Book(cmd) => commands::book::execute(cmd),
        Commands::New(cmd) => commands::new::execute(cmd),
        Commands::Check(cmd) => commands::check::execute(cmd),
        Commands::Dev(cmd) => commands::dev::execute(cmd, &[], false).map(|(r, _)| r),
        Commands::Docs(cmd) => commands::docs::execute(cmd),
        Commands::Doctor(cmd) => commands::doctor::execute(cmd),
        Commands::Explain(cmd) => commands::explain::execute(cmd),
        Commands::Format(cmd) => commands::format::execute(cmd),
        Commands::Launch(cmd) => commands::launch::execute(cmd),
        Commands::License(cmd) => commands::license::execute(cmd),
        Commands::Link(cmd) => commands::link::execute(cmd),
        Commands::Build(cmd) => commands::build::execute(cmd),
        Commands::Clean(cmd) => commands::clean::execute(cmd),
        Commands::Keys(cmd) => commands::keys::execute(cmd),
        Commands::Release(cmd) => commands::release::execute(cmd),
        Commands::Publish(cmd) => commands::publish::execute(cmd),
        Commands::Localization(cmd) => commands::localization::execute(cmd),
        Commands::Script(cmd) => commands::script::execute(cmd),
        Commands::Test(cmd) => commands::test::execute(cmd),
        Commands::Utils(cmd) => commands::utils::execute(cmd),
        Commands::Value(cmd) => commands::value::execute(cmd),
        Commands::Wiki(cmd) => commands::wiki::execute(cmd),
        Commands::Manage(cmd) => commands::manage::execute(cmd),
        #[cfg(windows)]
        Commands::Photoshoot(cmd) => commands::photoshoot::execute(cmd),
    };

    match report {
        Ok(report) => {
            if format.is_machine() {
                println!("{}", output::machine(&report, format)?);
            } else {
                report.write_to_stdout();
            }
            if !is_simple_command {
                report.write_ci_annotations()?;
            }
            if report.failed() {
                if debug {
                    // Return instead of exiting, so tests can observe the failure
                    return Err(Error::ReportFailed);
                }
                std::process::exit(1);
            }
        }
        Err(e) => {
            error!("Failed to execute command:\n{e}");
            if debug {
                return Err(e);
            }
            std::process::exit(1);
        }
    }

    match update_thread.join() {
        Err(e) => {
            error!("Failed to check for updates: {e:?}");
        }
        Ok(Some(lines)) => {
            for line in lines {
                tracing::info!("{}", line);
            }
        }
        Ok(None) => {}
    }

    Ok(())
}

#[must_use]
pub fn is_ci() -> bool {
    // TODO: replace with crate if a decent one comes along
    let checks = vec![
        "CI",
        "APPVEYOR",
        "SYSTEM_TEAMFOUNDATIONCOLLECTIONURI",
        "bamboo_planKey",
        "BITBUCKET_COMMIT",
        "BITRISE_IO",
        "BUDDY_WORKSPACE_ID",
        "BUILDKITE",
        "CIRCLECI",
        "CIRRUS_CI",
        "CODEBUILD_BUILD_ARN",
        "DRONE",
        "DSARI",
        "GITLAB_CI",
        "GO_PIPELINE_LABEL",
        "HUDSON_URL",
        "MAGNUM",
        "NETLIFY_BUILD_BASE",
        "PULL_REQUEST",
        "NEVERCODE",
        "SAILCI",
        "SEMAPHORE",
        "SHIPPABLE",
        "TDDIUM",
        "STRIDER",
        "TEAMCITY_VERSION",
        "TRAVIS",
    ];
    for check in checks {
        if std::env::var(check).is_ok() {
            return true;
        }
    }
    false
}

/// Check for updates to HEMTT
///
/// # Returns
/// If an update is available, a message to display to the user
///
/// # Panics
/// If the user's home directory does not exist
fn check_for_update() -> Option<Vec<String>> {
    if is_ci() {
        return None;
    }
    let mut out = Vec::new();
    match update::check() {
        Ok(Some(version)) => {
            out.push(format!("HEMTT {version} is available, please update"));
        }
        Err(e) => {
            error!("Failed to check for updates: {e}");
            return None;
        }
        _ => return None,
    }
    Some(out)
}

#[derive(clap::ValueEnum, Clone, Default, Debug, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TableFormat {
    /// an ascii table for the terminal
    #[default]
    Ascii,
    /// compact json, ideal for machines
    Json,
    /// pretty json, ideal for humans
    PrettyJson,
    /// a markdown table, ideal for documentation or GitHub
    Markdown,
}
