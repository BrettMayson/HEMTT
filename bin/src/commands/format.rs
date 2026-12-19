use std::path::{Path, PathBuf};

use hemtt_common::config::{FormatIndent, FormatOptions};
use hemtt_format::{Indent, Language, format};
use hemtt_sqf::parser::database::Database;
use rayon::iter::{IntoParallelIterator, ParallelIterator};

use crate::{Error, context::Context, report::Report};

#[derive(clap::Parser)]
#[command(verbatim_doc_comment)]
/// Format SQF and config files
///
/// Only white space is changed: the indentation, and the spaces in a line. Where lines end is up to you.
///
/// ```sqf
/// if(_a==1)then{
///   {_x setDamage [1,false]}forEach _units ;
/// };
/// ```
///
/// becomes
///
/// ```sqf
/// if (_a == 1) then {
///     {_x setDamage [1, false]} forEach _units;
/// };
/// ```
///
/// What is in the brackets of a macro is not changed, as a space in it can matter. Preprocessor lines are not changed either.
///
/// ## Configuration
///
/// **.hemtt/project.toml**
///
/// ```toml
/// [format]
/// indent = 4 # number of spaces, or "tab"
/// exclude = ["addons/main/generated/*"] # files that are not formatted
/// ```
///
/// ## CI
///
/// Use `--check` to fail when a file is not formatted, without changing it.
pub struct Command {
    /// Files and folders to format, the `addons` and `optionals` folders if there are none
    paths: Vec<PathBuf>,
    #[arg(long, action = clap::ArgAction::SetTrue)]
    /// Only list the files that are not formatted, and fail if there are any
    check: bool,
}

enum Outcome {
    Formatted,
    Changed,
    Failed(String),
}

/// Execute the format command
///
/// # Errors
/// [`Error::ConfigNotFound`] if the current directory is not a HEMTT project
/// [`Error::ReportFailed`] if a file can't be formatted, or is not formatted with `--check`
pub fn execute(cmd: &Command) -> Result<Report, Error> {
    let ctx = Context::new(None, crate::context::PreservePrevious::Keep, false)?;
    let database = Database::a3_with_workspace(ctx.workspace_path(), false)?;
    let options = ctx.config().format();
    let indent = match options.indent() {
        FormatIndent::Spaces(size) => Indent::Spaces(size),
        FormatIndent::Tab => Indent::Tab,
    };

    let root = std::env::current_dir()?;
    let files = files(cmd, &root, options)?;
    let count = files.len();
    let is_command = |name: &str| database.is_command_name(name);
    let results = files
        .into_par_iter()
        .map(|file| {
            let outcome = format_file(&file, indent, &is_command, cmd.check)?;
            Ok((file, outcome))
        })
        .collect::<Result<Vec<_>, Error>>()?;

    let mut changed = 0;
    let mut failed = 0;
    for (file, outcome) in results {
        let file = file.strip_prefix(&root).unwrap_or(&file).display();
        match outcome {
            Outcome::Formatted => {}
            Outcome::Changed if cmd.check => {
                println!("{file} is not formatted");
                changed += 1;
            }
            Outcome::Changed => {
                println!("Formatted {file}");
                changed += 1;
            }
            Outcome::Failed(reason) => {
                println!("{file} can't be formatted, {reason}");
                failed += 1;
            }
        }
    }
    let formatted = count - changed - failed;
    if cmd.check {
        println!("{changed} of {count} files are not formatted");
    } else {
        println!("{changed} files formatted, {formatted} were already formatted");
    }
    if failed > 0 || (cmd.check && changed > 0) {
        return Err(Error::ReportFailed);
    }
    Ok(Report::new())
}

/// Every file with a language that can be formatted, sorted
fn files(cmd: &Command, root: &Path, options: &FormatOptions) -> Result<Vec<PathBuf>, Error> {
    let paths: Vec<PathBuf> = if cmd.paths.is_empty() {
        ["addons", "optionals"]
            .iter()
            .map(|folder| root.join(folder))
            .filter(|folder| folder.exists())
            .collect()
    } else {
        cmd.paths.iter().map(|path| root.join(path)).collect()
    };
    let mut files = Vec::new();
    for path in paths {
        for entry in walkdir::WalkDir::new(path) {
            let entry = entry.map_err(std::io::Error::from)?;
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap_or(path);
            let supported =
                Language::from_filename(&entry.file_name().to_string_lossy(), &|_| false).is_some();
            if entry.file_type().is_file() && supported && !options.is_excluded(relative) {
                files.push(path.to_path_buf());
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn format_file(
    path: &Path,
    indent: Indent,
    is_command: &dyn Fn(&str) -> bool,
    check: bool,
) -> Result<Outcome, Error> {
    let filename = path.file_name().unwrap_or_default().to_string_lossy();
    let Some(language) = Language::from_filename(&filename, is_command) else {
        return Ok(Outcome::Formatted);
    };
    let Ok(content) = String::from_utf8(fs_err::read(path)?) else {
        return Ok(Outcome::Failed("it is not UTF-8".to_string()));
    };
    let formatted = match format(&content, language, indent) {
        Ok(formatted) => formatted,
        Err(hemtt_format::Error::Syntax { at, message }) => {
            let line = content[..at.min(content.len())].matches('\n').count() + 1;
            return Ok(Outcome::Failed(format!("{message} (line {line})")));
        }
        Err(error) => return Ok(Outcome::Failed(error.to_string())),
    };
    if formatted == content {
        return Ok(Outcome::Formatted);
    }
    if !check {
        fs_err::write(path, formatted)?;
    }
    Ok(Outcome::Changed)
}
