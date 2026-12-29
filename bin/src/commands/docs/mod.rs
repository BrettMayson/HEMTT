use std::path::PathBuf;

use hemtt_workspace::addons::Addon;
use regex::Regex;

use crate::{
    Error,
    context::{Context, PreservePrevious},
    report::Report,
};

mod header;
mod page;

use header::Header;

#[derive(clap::Parser)]
#[command(verbatim_doc_comment)]
/// Write documentation for the functions of your mod
///
/// `hemtt docs` reads the comment at the start of each function's file, and writes a Markdown page for each addon, with an index. The pages can be read on GitHub, or used in a website made with mdBook, Jekyll, and others.
///
/// Files named `fnc_*.sqf` and `fn_*.sqf` are functions. Their headers can be in the style of ACE3:
///
/// ```sqf,fp=addons/main/functions/fnc_heal.sqf
/// /*
///  * Author: ABE Team
///  * Heals a unit.
///  *
///  * Arguments:
///  * 0: Unit <OBJECT>
///  * 1: How much to heal <NUMBER> (default: 1)
///  *
///  * Return Value:
///  * Unit was healed <BOOL>
///  *
///  * Example:
///  * [player, 0.5] call abe_main_fnc_heal;
///  *
///  * Public: Yes
///  */
/// ```
///
/// or in the style of CBA, with `Function:`, `Description:`, `Parameters:`, `Returns:`, `Examples:`, and `Author:`.
///
/// Use `--public` to only write about the functions that other mods can use.
pub struct Command {
    #[arg(long, short, default_value = ".hemttout/docs")]
    /// Folder to write the pages to, existing pages are replaced
    output: PathBuf,
    #[arg(long, action = clap::ArgAction::SetTrue)]
    /// Only functions with `Public: Yes` in their header
    public: bool,
    #[arg(long, action = clap::ArgAction::SetTrue)]
    /// Write all documentation to index.md instead of separate addon pages
    singlepage: bool,
}

struct Function {
    name: String,
    /// The file, from the root of the project
    file: String,
    header: Header,
}

/// Execute the docs command
///
/// # Errors
/// [`Error::ConfigNotFound`] if the current directory is not a HEMTT project
/// [`Error::Io`] if a page can't be written
pub fn execute(cmd: &Command) -> Result<Report, Error> {
    let ctx = Context::new(None, PreservePrevious::Keep, false)?;
    let prefix = ctx.config().prefix();
    let mut pages = Vec::new();
    let mut documented = 0;
    let mut missing = 0;
    for addon in ctx.addons() {
        let mut functions = Vec::new();
        for (file, name, text) in files(addon)? {
            let Some(header) = Header::parse(&text) else {
                debug!("{file} has no header");
                missing += 1;
                continue;
            };
            if cmd.public && !header.public {
                continue;
            }
            functions.push(Function {
                name: full_name(&header, prefix, addon.name(), &file, &name),
                file,
                header,
            });
        }
        if functions.is_empty() {
            continue;
        }
        functions.sort_by_key(|function| function.name.to_lowercase());
        documented += functions.len();
        pages.push((addon.name().to_string(), functions));
    }
    if pages.is_empty() {
        println!("No functions to document");
        note_missing(missing);
        return Ok(Report::new());
    }

    pages.sort_by(|a, b| a.0.cmp(&b.0));
    fs_err::create_dir_all(&cmd.output)?;
    if cmd.singlepage {
        fs_err::write(
            cmd.output.join("index.md"),
            page::singlepage(ctx.config().name(), &pages),
        )?;
    } else {
        for (addon, functions) in &pages {
            fs_err::write(
                cmd.output.join(format!("{addon}.md")),
                page::addon(addon, functions),
            )?;
        }
        fs_err::write(
            cmd.output.join("index.md"),
            page::index(ctx.config().name(), &pages),
        )?;
    }
    println!(
        "Documented {documented} functions of {} addons in {}",
        pages.len(),
        cmd.output.display()
    );
    note_missing(missing);
    Ok(Report::new())
}

fn note_missing(missing: usize) {
    if missing > 0 {
        println!("{missing} functions have no header, use -v to list them");
    }
}

/// The files of functions in an addon: path, name of the function, and content
fn files(addon: &Addon) -> Result<Vec<(String, String, String)>, Error> {
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(addon.folder_pathbuf()).sort_by_file_name() {
        let entry = entry.map_err(std::io::Error::from)?;
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !entry.file_type().is_file() {
            continue;
        }
        let Some(name) = function_name(&file_name) else {
            continue;
        };
        let text = String::from_utf8_lossy(&fs_err::read(entry.path())?).to_string();
        files.push((
            entry.path().to_string_lossy().replace('\\', "/"),
            name.to_string(),
            text,
        ));
    }
    Ok(files)
}

/// The `heal` of `fnc_heal.sqf`
fn function_name(file_name: &str) -> Option<&str> {
    let (stem, extension) = file_name.rsplit_once('.')?;
    let (start, name) = stem.split_once('_')?;
    (extension.eq_ignore_ascii_case("sqf")
        && ["fnc", "fn"]
            .iter()
            .any(|known| start.eq_ignore_ascii_case(known))
        && !name.is_empty())
    .then_some(name)
}

/// The name a function is called by
fn full_name(header: &Header, prefix: &str, addon: &str, file: &str, name: &str) -> String {
    if let Some(name) = &header.name {
        return name.clone();
    }
    // the example has the real one, also when it is from CfgFunctions
    let used = Regex::new(&format!(r"(?i)\b\w+_fnc_{}\b", regex::escape(name)))
        .expect("valid regex")
        .find_iter(&header.examples)
        .map(|found| found.as_str().to_string())
        .next();
    if let Some(used) = used {
        return used;
    }
    let file = file.rsplit('/').next().unwrap_or(file);
    if file.to_lowercase().starts_with("fnc_") {
        format!("{prefix}_{addon}_fnc_{name}")
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{full_name, function_name, header::Header};

    #[test]
    fn functions() {
        assert_eq!(function_name("fnc_heal.sqf"), Some("heal"));
        assert_eq!(function_name("fn_heal_all.SQF"), Some("heal_all"));
        assert_eq!(function_name("heal.sqf"), None);
        assert_eq!(function_name("XEH_preInit.sqf"), None);
        assert_eq!(function_name("fnc_heal.sqfc"), None);
    }

    #[test]
    fn names() {
        let name = |file, header: &Header| full_name(header, "abe", "main", file, "heal");
        let mut header = Header::default();
        assert_eq!(name("a/fnc_heal.sqf", &header), "abe_main_fnc_heal");
        assert_eq!(name("a/fn_heal.sqf", &header), "heal");
        header.examples = "[] call TAG_fnc_healAll;\n[] call TAG_fnc_Heal;".to_string();
        assert_eq!(name("a/fn_heal.sqf", &header), "TAG_fnc_Heal");
        header.name = Some("CBA_fnc_heal".to_string());
        assert_eq!(name("a/fn_heal.sqf", &header), "CBA_fnc_heal");
    }
}
