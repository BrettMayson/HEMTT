use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::{context::Context, report::Report, Error};

#[derive(clap::Parser)]
#[command(verbatim_doc_comment)]
/// Generate CfgFunctions.hpp files from addon function folders
///
/// Functions must use the `fn_*.sqf` naming convention. Existing
/// `CfgFunctions.hpp` files are updated in place.
pub struct Command {}

#[derive(Debug)]
struct FunctionCategory {
    name: String,
    source_path: PathBuf,
    functions: Vec<String>,
}

/// Execute the cfgfunctions utility
///
/// # Errors
/// [`Error::ConfigNotFound`] when not run from a HEMTT project
/// [`Error::Io`] when project files cannot be read or written
pub fn execute(_: &Command) -> Result<Report, Error> {
    let project = Context::read_project()?;
    let root = std::env::current_dir()?;
    let mut generated = 0;

    for folder in ["addons", "optionals"] {
        let folder = root.join(folder);
        if !folder.is_dir() {
            continue;
        }
        for entry in fs_err::read_dir(&folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                let (prefix, mainprefix) =
                    read_addon_prefixes(&entry.path()).unwrap_or_else(|| {
                        (
                            project.prefix().to_owned(),
                            project.mainprefix().map(str::to_owned),
                        )
                    });
                generated += generate_addon(&root, &entry.path(), &prefix, mainprefix.as_deref())?;
            }
        }
    }

    if generated == 0 {
        println!("No CfgFunctions.hpp files generated");
    } else {
        println!(
            "Generated {generated} CfgFunctions.hpp {}",
            if generated == 1 { "file" } else { "files" }
        );
    }

    Ok(Report::new())
}

#[derive(serde::Deserialize)]
struct AddonPrefixes {
    prefix: Option<String>,
    mainprefix: Option<String>,
}

fn read_addon_prefixes(addon_root: &Path) -> Option<(String, Option<String>)> {
    let content = fs_err::read_to_string(addon_root.join("addon.toml")).ok()?;
    let prefixes: AddonPrefixes = toml::from_str(&content).ok()?;
    Some((prefixes.prefix?, prefixes.mainprefix))
}

fn generate_addon(
    project_root: &Path,
    addon_root: &Path,
    prefix: &str,
    mainprefix: Option<&str>,
) -> Result<usize, Error> {
    let existing = find_existing_cfgfunctions(addon_root);
    let source_root = existing
        .as_ref()
        .and_then(|path| source_root_from_existing(addon_root, path))
        .or_else(|| default_source_root(addon_root));

    let Some(source_root) = source_root else {
        return Ok(0);
    };
    let functions = find_functions(&source_root)?;
    if functions.is_empty() {
        return Ok(0);
    }

    let existing_content = existing.as_ref().map(fs_err::read_to_string).transpose()?;
    let metadata = existing_content
        .as_deref()
        .map(existing_metadata)
        .unwrap_or_default();
    let addon_name = addon_root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("addon");
    let top_class = metadata.top_class.unwrap_or_else(|| pascal_case(prefix));
    let tag = metadata.tag.unwrap_or_else(|| prefix.to_uppercase());
    let mut categories = group_functions(&source_root, &functions);

    apply_existing_category_names(&mut categories, &existing_content);
    categories.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then(left.name.cmp(&right.name))
    });

    let output = existing.unwrap_or_else(|| {
        if source_root == addon_root.join("cfgFunctions") {
            source_root.join("cfgFunctions.hpp")
        } else {
            addon_root.join("CfgFunctions.hpp")
        }
    });
    let output_content = render_cfgfunctions(
        &top_class,
        &tag,
        addon_name,
        addon_root,
        &categories,
        project_root,
        mainprefix,
        prefix,
    );
    fs_err::create_dir_all(output.parent().unwrap_or(project_root))?;
    fs_err::write(output, output_content)?;
    Ok(1)
}

#[derive(Default)]
struct ExistingMetadata {
    top_class: Option<String>,
    tag: Option<String>,
}

fn existing_metadata(content: &str) -> ExistingMetadata {
    let top_class = content
        .lines()
        .find(|line| line.contains("tag ="))
        .and_then(|_| {
            content
                .lines()
                .filter(|line| line.contains("class "))
                .find_map(|line| {
                    let rest = line.split_once("class ")?.1;
                    let name = rest.split([' ', '{']).next()?;
                    (name != "CfgFunctions").then(|| name.to_owned())
                })
        });
    let tag = content
        .lines()
        .find_map(|line| line.split_once("tag ="))
        .and_then(|(_, rest)| rest.trim().strip_prefix('"'))
        .and_then(|rest| rest.split('"').next())
        .map(str::to_owned);

    ExistingMetadata { top_class, tag }
}

fn find_existing_cfgfunctions(addon_root: &Path) -> Option<PathBuf> {
    walkdir::WalkDir::new(addon_root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .find(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case("cfgfunctions.hpp"))
        })
        .map(|entry| entry.into_path())
}

fn source_root_from_existing(addon_root: &Path, existing: &Path) -> Option<PathBuf> {
    let parent = existing.parent()?;
    if parent
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("cfgFunctions"))
    {
        return Some(parent.to_path_buf());
    }

    let candidates = [
        addon_root.join("functions"),
        addon_root.join("cfgFunctions"),
    ];
    candidates
        .into_iter()
        .find(|candidate| candidate.is_dir())
        .or_else(|| Some(addon_root.to_owned()))
}

fn default_source_root(addon_root: &Path) -> Option<PathBuf> {
    let candidates = [
        addon_root.join("functions"),
        addon_root.join("cfgFunctions"),
    ];
    candidates
        .into_iter()
        .find(|candidate| candidate.is_dir())
        .or_else(|| Some(addon_root.to_owned()))
}

fn find_functions(source_root: &Path) -> Result<Vec<PathBuf>, Error> {
    let mut functions = Vec::new();
    for entry in walkdir::WalkDir::new(source_root)
        .into_iter()
        .filter_entry(|entry| {
            entry
                .file_name()
                .to_str()
                .is_none_or(|name| !name.eq_ignore_ascii_case("cfgfunctions.hpp"))
        })
    {
        let entry = entry?;
        if entry.file_type().is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("fn_") && name.ends_with(".sqf"))
        {
            functions.push(entry.into_path());
        }
    }
    Ok(functions)
}

fn group_functions(source_root: &Path, functions: &[PathBuf]) -> Vec<FunctionCategory> {
    let mut groups: BTreeMap<String, (PathBuf, Vec<String>)> = BTreeMap::new();
    for function in functions {
        let relative = function.strip_prefix(source_root).unwrap_or(function);
        let parent = relative.parent().unwrap_or_else(|| Path::new(""));
        let (category, source_path) = if parent.as_os_str().is_empty() {
            ("Functions".to_owned(), source_root.to_owned())
        } else {
            let category = parent
                .components()
                .next()
                .and_then(|component| component.as_os_str().to_str())
                .unwrap_or("Functions")
                .to_owned();
            (category.clone(), source_root.join(category))
        };
        let name = function
            .file_stem()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("fn_"))
            .unwrap_or("function")
            .to_owned();
        let group = groups
            .entry(category)
            .or_insert_with(|| (source_path, Vec::new()));
        group.1.push(name);
    }

    groups
        .into_iter()
        .map(|(name, (source_path, mut functions))| {
            functions.sort_by(|left, right| {
                left.to_lowercase()
                    .cmp(&right.to_lowercase())
                    .then(left.cmp(right))
            });
            FunctionCategory {
                name,
                source_path,
                functions,
            }
        })
        .collect()
}

fn apply_existing_category_names(
    categories: &mut [FunctionCategory],
    existing_content: &Option<String>,
) {
    let Some(content) = existing_content else {
        return;
    };
    let names = existing_category_names(content);
    if categories.len() == 1 && names.len() == 1 {
        categories[0].name = names[0].clone();
        return;
    }

    for category in categories {
        if let Some(name) = names.iter().find(|name| {
            name.eq_ignore_ascii_case(&category.name)
                || pascal_case(name).eq_ignore_ascii_case(&pascal_case(&category.name))
        }) {
            category.name = name.clone();
        }
    }
}

fn existing_category_names(content: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut current_category = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("class ") {
            current_category = trimmed
                .strip_prefix("class ")
                .and_then(|rest| rest.split([' ', '{']).next())
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned);
        }
        if trimmed.contains("file =") {
            if let Some(name) = current_category.take() {
                names.push(name);
            }
        }
    }
    names
}

fn render_cfgfunctions(
    top_class: &str,
    tag: &str,
    addon_name: &str,
    addon_root: &Path,
    categories: &[FunctionCategory],
    project_root: &Path,
    mainprefix: Option<&str>,
    prefix: &str,
) -> String {
    let mut output = String::from("class CfgFunctions\n{\n");
    output.push_str(&format!("    class {top_class}\n    {{\n"));
    output.push_str(&format!("        tag = \"{tag}\";\n"));

    for category in categories {
        let source_relative = category.source_path.strip_prefix(addon_root).unwrap_or(
            category
                .source_path
                .strip_prefix(project_root)
                .unwrap_or(&category.source_path),
        );
        let source_relative = source_relative.to_string_lossy().replace('/', "\\");
        let file = config_file_path(mainprefix, prefix, addon_name, &source_relative);
        output.push_str(&format!("        class {}\n        {{\n", category.name));
        output.push_str(&format!("            file = \"{file}\";\n"));
        for function in &category.functions {
            output.push_str(&format!("            class {function} {{}};\n"));
        }
        output.push_str("        };\n");
    }

    output.push_str("    };\n};\n");
    output
}

fn config_file_path(
    mainprefix: Option<&str>,
    prefix: &str,
    addon_name: &str,
    source_relative: &str,
) -> String {
    let mut path = String::new();
    if let Some(mainprefix) = mainprefix {
        path.push_str(&format!("\\{mainprefix}\\"));
    } else {
        path.push('\\');
    }
    path.push_str(prefix);
    path.push_str("\\addons\\");
    path.push_str(addon_name);
    path.push('\\');
    path.push_str(
        source_relative
            .split('\\')
            .skip_while(|part| *part == addon_name)
            .collect::<Vec<_>>()
            .join("\\")
            .trim_start_matches('\\'),
    );
    path
}

fn pascal_case(value: &str) -> String {
    let mut result = String::new();
    let mut uppercase = true;
    for character in value.chars() {
        if character == '_' || character == '-' {
            uppercase = true;
        } else if uppercase {
            result.extend(character.to_uppercase());
            uppercase = false;
        } else {
            result.extend(character.to_lowercase());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{group_functions, pascal_case, render_cfgfunctions};

    #[test]
    fn reads_addon_prefixes() {
        let directory = hemtt_test::directory::TemporaryDirectory::new();
        let root = directory.as_ref().join("addon");
        std::fs::create_dir_all(&root).expect("create addon directory");
        std::fs::write(
            root.join("addon.toml"),
            "prefix = \"example\"\nmainprefix = \"x\"\n",
        )
        .expect("write addon prefixes");

        let (prefix, mainprefix) = super::read_addon_prefixes(&root).expect("read addon prefixes");
        assert_eq!(prefix, "example");
        assert_eq!(mainprefix.as_deref(), Some("x"));
    }

    #[test]
    fn falls_back_when_addon_prefixes_are_unavailable() {
        let directory = hemtt_test::directory::TemporaryDirectory::new();
        let root = directory.as_ref().join("addon");
        std::fs::create_dir_all(&root).expect("create addon directory");

        assert!(super::read_addon_prefixes(&root).is_none());
    }

    #[test]
    fn sorts_categories_and_functions() {
        let root = std::path::Path::new("project/addons/main/cfgFunctions");
        let functions = vec![
            root.join("zeta").join("fn_zed.sqf"),
            root.join("alpha").join("fn_beta.sqf"),
            root.join("alpha").join("fn_alpha.sqf"),
        ];
        let categories = group_functions(root, &functions);

        assert_eq!(categories[0].name, "alpha");
        assert_eq!(categories[0].functions, ["alpha", "beta"]);
        assert_eq!(categories[1].name, "zeta");
    }

    #[test]
    fn renders_sorted_cfgfunctions() {
        let categories = vec![super::FunctionCategory {
            name: "Common".to_owned(),
            source_path: std::path::PathBuf::from("project/addons/main/cfgFunctions/Common"),
            functions: vec!["alpha".to_owned(), "beta".to_owned()],
        }];
        let output = render_cfgfunctions(
            "Example",
            "EX",
            "main",
            std::path::Path::new("project/addons/main"),
            &categories,
            std::path::Path::new("project"),
            Some("x"),
            "ex",
        );

        assert!(output.contains("class Example"));
        assert!(output.contains("tag = \"EX\""));
        assert!(output.contains("class Common"));
        assert!(output.contains("class alpha"));
        assert!(output.contains("class beta"));
        assert!(output.contains("file = \"\\x\\ex\\addons\\main\\cfgFunctions\\Common\""));
    }

    #[test]
    fn reads_category_names_with_braces_on_next_line() {
        let content = r#"class CfgFunctions
{
    class Example
    {
        tag = "EX";
        class ACEArsenal
        {
            file = "\x\ex\addons\ace\functions";
        };
    };
};"#;
        let names = super::existing_category_names(content);
        assert_eq!(names, ["ACEArsenal"]);
    }

    #[test]
    fn converts_prefix_to_class_name() {
        assert_eq!(pascal_case("my_mod"), "MyMod");
    }
}
