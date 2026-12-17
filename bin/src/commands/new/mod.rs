use std::{
    io::{IsTerminal, Write},
    path::Path,
};

use clap::builder::{NonEmptyStringValueParser, PossibleValue, PossibleValuesParser};
use dialoguer::Input;

use crate::{
    commands::new::error::{
        bcne1_not_terminal::TerminalNotInput, bcne2_folder_exists::FolderExists,
    },
    error::Error,
    modules::Licenses,
    report::Report,
};

mod error;

#[derive(clap::Parser)]
#[command(arg_required_else_help = true, verbatim_doc_comment)]
/// Create a new project
///
/// `hemtt new` is used to create a new mod. It will create a new folder with the name you provide, and create some starting files.
///
/// ## Interactive Setup
///
/// HEMTT will ask for:
///
/// - The full name of your mod
/// - The author of your mod
/// - The prefix of your mod (used for addon naming)
/// - The main prefix of your mod (folder prefix like 'z')
/// - A license for your mod
///
/// Anything given as an option is not asked for.
///
/// ## Without Prompts
///
/// When `--name`, `--author`, and `--prefix` are all given, HEMTT does not ask anything.
/// The main prefix is then `z`, and no license is added, unless they are given too.
/// Use this in scripts, or when there is no interactive terminal.
///
/// ```bash
/// hemtt new my_mod --name "Advanced Banana Environment" --author "ABE Team" --prefix abe --license mit
/// ```
///
/// ## Generated Structure
///
/// - `.hemtt/project.toml` - Project configuration
/// - `addons/` - Empty folder for your addons
/// - `LICENSE` - The selected license
/// - `.gitignore` - Standard git ignore patterns
///
/// The folder is also set up as a git repository.
/// See [Your First Mod](../getting-started.md) for how to add an addon.
pub struct Command {
    #[clap(name = "folder", verbatim_doc_comment)]
    /// The folder of the new project
    ///
    /// This will create a new folder with the name you provide in the current directory.
    /// It should be a valid folder name, using only letters, numbers, and underscores.
    /// This name is typically lowercase and used for the directory, not the display name.
    ///
    /// Example: `hemtt new my_mod`
    folder: String,

    #[arg(long = "name", value_name = "NAME", value_parser = NonEmptyStringValueParser::new())]
    /// The full name of the mod
    ///
    /// Example: `--name "Advanced Banana Environment"`
    project_name: Option<String>,

    #[arg(long, value_parser = NonEmptyStringValueParser::new())]
    /// The author of the mod
    ///
    /// Example: `--author "ABE Team"`
    author: Option<String>,

    #[arg(long, value_parser = NonEmptyStringValueParser::new())]
    /// The prefix of the mod, used for addon naming
    ///
    /// Example: `--prefix abe`
    prefix: Option<String>,

    #[arg(long, value_parser = NonEmptyStringValueParser::new())]
    /// The main prefix of the mod, `z` if it is not asked for
    mainprefix: Option<String>,

    #[arg(long, ignore_case = true, value_parser = PossibleValuesParser::new(Licenses::names().chain([PossibleValue::new("none")])))]
    /// The license of the mod, none if it is not asked for
    license: Option<String>,
}

impl Command {
    /// The options that are needed to create a project without asking anything
    fn missing(&self) -> Vec<&'static str> {
        [
            ("--name", &self.project_name),
            ("--author", &self.author),
            ("--prefix", &self.prefix),
        ]
        .into_iter()
        .filter(|(_, value)| value.is_none())
        .map(|(option, _)| option)
        .collect()
    }
}

/// Execute the new command
///
/// # Errors
/// [`Error`] depending on the modules
///
/// # Panics
/// If there is a problem with dialoguer
pub fn execute(cmd: &Command) -> Result<Report, Error> {
    let mut report = Report::new();

    let missing = cmd.missing();
    let interactive = !missing.is_empty();
    if interactive && !std::io::stdin().is_terminal() {
        report.push(TerminalNotInput::code(missing));
        return Ok(report);
    }

    let path = Path::new(&cmd.folder);
    if path.exists() {
        report.push(FolderExists::code(cmd.folder.clone()));
        return Ok(report);
    }

    let full_name = value_or_ask(
        cmd.project_name.as_ref(),
        "Project Name",
        "Advanced Banana Environment",
    )?;
    let author = value_or_ask(cmd.author.as_ref(), "Author", "ABE Team")?;
    let prefix = value_or_ask(cmd.prefix.as_ref(), "Prefix", "abe")?;
    let mainprefix = match &cmd.mainprefix {
        Some(mainprefix) => mainprefix.clone(),
        None if interactive => Input::new()
            .with_prompt("Main Prefix")
            .with_initial_text("z")
            .interact_text()?,
        None => String::from("z"),
    };
    let license = match &cmd.license {
        Some(license) => Licenses::get_by_name(license, &author),
        None if interactive => Licenses::select(&author),
        None => None,
    };

    fs_err::create_dir(path)?;
    fs_err::create_dir(path.join("addons"))?;

    git2::Repository::init(path)?;

    // Create .hemtt/project.toml
    let hemtt_path = path.join(".hemtt");
    fs_err::create_dir(&hemtt_path)?;
    fs_err::write(
        hemtt_path.join("project.toml"),
        format!(
            "name = {}\nauthor = {}\nprefix = {}\nmainprefix = {}\n",
            toml_string(&full_name)?,
            toml_string(&author)?,
            toml_string(&prefix)?,
            toml_string(&mainprefix)?,
        ),
    )?;

    // Create .gitignore
    let mut file = fs_err::File::create(path.join(".gitignore"))?;
    file.write_all(b"*.pbo\n.hemttout\nhemtt\nhemtt.exe\n*.biprivatekey\n*.hemttprivatekey\n")?;

    // Create LICENSE
    if let Some(license) = license {
        crate::commands::license::write_license_file(&license, &path.join("LICENSE"))?;
    }

    println!("Created `{}`", path.display());

    Ok(report)
}

/// Use the value given as an option, or ask for it
fn value_or_ask(value: Option<&String>, prompt: &str, example: &str) -> Result<String, Error> {
    if let Some(value) = value {
        return Ok(value.clone());
    }
    println!("Example: {example}");
    Ok(Input::new().with_prompt(prompt).interact_text()?)
}

/// Quote and escape a value, a JSON string is also a valid TOML string
fn toml_string(value: &str) -> Result<String, Error> {
    Ok(serde_json::to_string(value)?)
}
