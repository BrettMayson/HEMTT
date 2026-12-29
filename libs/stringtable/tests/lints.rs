#![allow(clippy::unwrap_used)]

use std::io::Write;

use hemtt_common::config::ProjectConfig;
use hemtt_stringtable::{
    Project,
    analyze::{lint_all, lint_one},
};
use hemtt_workspace::{
    LayerType,
    reporting::{Codes, Diagnostic, WorkspaceFiles},
};

const ROOT: &str = "tests/lints/";

macro_rules! lint {
    ($dir:ident) => {
        paste::paste! {
            #[test]
            fn [<simple_ $dir>]() {
                insta::assert_snapshot!(lint(stringify!($dir)));
            }
        }
    };
}

lint!(l01_sorted);
lint!(l02_usage_single_quotes);
lint!(l03_no_newlines_in_tags);
lint!(l04_language_empty);
lint!(l05_unknown_language);
lint!(l06_key_prefix);
lint!(l06_key_prefix_many);

/// The codes of L06 for a stringtable that is only in memory
fn key_prefix(content: &str, config: Option<&str>) -> Vec<Diagnostic> {
    let config = config
        .map(|file| ProjectConfig::from_file(&std::path::Path::new(ROOT).join(file)).unwrap());
    let workspace = hemtt_workspace::Workspace::builder()
        .memory()
        .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
        .unwrap();
    let source = workspace.join("stringtable.xml").unwrap();
    source
        .create_file()
        .unwrap()
        .write_all(content.as_bytes())
        .unwrap();
    lint_one(&Project::read(source).unwrap(), config.as_ref(), vec![])
        .iter()
        .filter(|code| code.ident() == "L-L06")
        .map(|code| code.diagnostic().unwrap())
        .collect()
}

#[test]
fn l06_key_prefix_ignore() {
    let content = fs_err::read_to_string("tests/lints/l06_key_prefix.xml").unwrap();
    assert_eq!(key_prefix(&content, None).len(), 3);
    let codes = key_prefix(&content, Some("l06_key_prefix.toml"));
    assert_eq!(codes.len(), 1);
    assert_eq!(codes[0].suggestions, ["STR_MyMod_Nested"]);
}

#[test]
fn l06_key_prefix_positions() {
    // Line endings and other characters before the key don't move the label
    let content = "<Project name=\"é\">\r\n<Package name=\"ü\">\r\n<Key ID=\"Wrong\"><English>é</English></Key>\r\n<Key ID=\"wrong\"/>\r\n<Key ID  =  \"Spaces\"/>\r\n</Package>\r\n</Project>\r\n";
    let codes = key_prefix(content, None);
    // Files are always read without `\r`
    let content = content.replace('\r', "");
    let labelled = codes
        .iter()
        .flat_map(|code| &code.labels)
        .map(|label| &content[label.range().clone()])
        .collect::<Vec<_>>();
    assert_eq!(labelled, ["Wrong", "wrong"]);
    // The position of this one isn't found, but it is still reported
    assert_eq!(codes.len(), 3);
    assert!(codes[2].message.contains("`Spaces`"));
    assert_eq!(codes[2].notes, ["The key is in `/stringtable.xml`"]);
}

fn lint(file: &str) -> String {
    let folder = std::path::PathBuf::from(ROOT);
    let workspace = hemtt_workspace::Workspace::builder()
        .physical(&folder, LayerType::Source)
        .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
        .unwrap();
    let source = workspace.join(format!("{file}.xml")).unwrap();
    let workspace_files = WorkspaceFiles::new();
    let stringtable = Project::read(source).unwrap();

    let mut codes: Codes = Vec::new();
    codes.extend(lint_one(&stringtable, None, vec![]));
    codes.extend(lint_all(&vec![stringtable], None, vec![]));

    codes.retain(|e| {
        e.ident().starts_with(&format!(
            "L-{}",
            file.split_once('_').unwrap().0.to_uppercase()
        ))
    });

    codes
        .iter()
        .map(|e| e.diagnostic().unwrap().to_string(&workspace_files))
        .collect::<Vec<_>>()
        .join("\n")
        .replace('\r', "")
}
