//! Names shared across a project in the CBA/ACE layout: functions and
//! global variables, each written several ways.
//!
//! | Written as | Means |
//! | --- | --- |
//! | `FUNC(x)`, `QFUNC(x)`, `DFUNC(x)`, `LINKFUNC(x)`, `PREP(x)` | function `x` of this addon |
//! | `EFUNC(a,x)`, `QEFUNC(a,x)` | function `x` of addon `a` |
//! | `prefix_a_fnc_x` | function `x` of addon `a` |
//! | `GVAR(x)`, `QGVAR(x)`, `QQGVAR(x)` | variable `x` of this addon |
//! | `EGVAR(a,x)`, `QEGVAR(a,x)`, `QQEGVAR(a,x)` | variable `x` of addon `a` |
//! | `prefix_a_x` | variable `x` of addon `a` |
//!
//! Each occurrence is resolved to a [`Target`], so all the ways of writing
//! the same name are found together.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use hemtt_workspace::WorkspacePath;
use regex::Regex;
use tower_lsp::lsp_types::{
    DocumentHighlight, DocumentHighlightKind, Location, Position, Range as LspRange,
};
use url::Url;

use crate::{
    files::FileCache,
    functions,
    lexer::Language,
    lint,
    text::{self, LineIndex},
    workspace::{EditorWorkspace, EditorWorkspaces},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Function,
    Variable,
}

/// A function or global variable, by the addon that owns it and its short
/// name, lowercase since SQF names are case-insensitive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    pub addon: String,
    pub name: String,
}

impl Target {
    pub fn new(kind: Kind, addon: &str, name: &str) -> Self {
        Self {
            kind,
            addon: addon.to_lowercase(),
            name: name.to_lowercase(),
        }
    }
}

/// What a file needs to resolve the names written in it.
pub struct Context<'a> {
    /// The addon the file is in, for the forms that don't name one
    pub addon: Option<&'a str>,
    /// The project prefix, for the full `prefix_addon_name` forms
    pub prefix: Option<&'a str>,
    /// Every addon in the project; a full name can only be split into
    /// addon and name by knowing which addons exist
    pub addons: &'a [String],
}

static MACRO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:(Q{0,2})(E?)(GVAR)|(Q?)([ED]?)(FUNC)|(LINKFUNC|PREP))\(\s*(\w+)\s*(?:,\s*(\w+)\s*)?\)",
    )
    .expect("valid regex")
});
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\w+\b").expect("valid regex"));

/// Every function and global variable written in `text`, with the byte
/// range of each.
pub fn find(text: &str, context: &Context<'_>) -> Vec<(Target, Range<usize>)> {
    let mut found = Vec::new();
    for caps in MACRO.captures_iter(text) {
        let whole = caps.get(0).expect("group 0 always matches");
        let first = &caps[8];
        let second = caps.get(9).map(|m| m.as_str());
        let external = caps.get(2).is_some_and(|m| !m.is_empty())
            || caps.get(5).is_some_and(|m| m.as_str() == "E");
        let kind = if caps.get(3).is_some() {
            Kind::Variable
        } else {
            Kind::Function
        };
        let target = match (external, second) {
            (true, Some(name)) => Target::new(kind, first, name),
            (false, None) => match context.addon {
                Some(addon) => Target::new(kind, addon, first),
                None => continue,
            },
            _ => continue,
        };
        found.push((target, whole.range()));
    }
    if let Some(prefix) = context.prefix {
        let prefix = format!("{}_", prefix.to_lowercase());
        for word in WORD.find_iter(text) {
            if let Some(target) = full_name(word.as_str(), &prefix, context.addons) {
                found.push((target, word.range()));
            }
        }
    }
    found.sort_by_key(|(_, range)| range.start);
    found
}

/// `prefix_addon_fnc_name` or `prefix_addon_name`, where `prefix` ends in `_`.
fn full_name(word: &str, prefix: &str, addons: &[String]) -> Option<Target> {
    let lower = word.to_lowercase();
    let rest = lower.strip_prefix(prefix)?;
    // the longest addon that fits, so `ace_medical_ai_x` is `medical_ai`
    let addon = addons
        .iter()
        .filter(|addon| {
            rest.len() > addon.len()
                && rest.starts_with(addon.to_lowercase().as_str())
                && rest.as_bytes()[addon.len()] == b'_'
        })
        .max_by_key(|addon| addon.len())?;
    let name = &rest[addon.len() + 1..];
    if let Some(function) = name.strip_prefix("fnc_") {
        return (!function.is_empty()).then(|| Target::new(Kind::Function, addon, function));
    }
    (!name.is_empty()).then(|| Target::new(Kind::Variable, addon, name))
}

/// The name at byte `offset` of `text`, with the range it is written at.
pub fn at(text: &str, offset: usize, context: &Context<'_>) -> Option<(Target, Range<usize>)> {
    // only the line holding the cursor needs to be read
    let start = text[..offset.min(text.len())]
        .rfind('\n')
        .map_or(0, |i| i + 1);
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    find(&text[start..end], context)
        .into_iter()
        .find(|(_, range)| range.start <= offset - start && offset - start <= range.end)
        .map(|(target, range)| (target, start + range.start..start + range.end))
}

/// What the files of `workspace` need to resolve names: its prefix and its
/// addons.
pub struct Project {
    pub prefix: Option<String>,
    pub addons: Vec<String>,
}

impl Project {
    pub fn of(workspace: &EditorWorkspace) -> Self {
        let mut addons = Vec::new();
        for folder in ["addons", "optionals"] {
            if let Ok(entries) = fs_err::read_dir(workspace.root_disk().join(folder)) {
                addons.extend(
                    entries
                        .flatten()
                        .filter(|e| e.path().is_dir())
                        .map(|e| e.file_name().to_string_lossy().to_lowercase()),
                );
            }
        }
        Self {
            prefix: workspace.config().map(|c| c.prefix().to_string()),
            addons,
        }
    }

    pub fn context<'a>(&'a self, addon: Option<&'a str>) -> Context<'a> {
        Context {
            addon,
            prefix: self.prefix.as_deref(),
            addons: &self.addons,
        }
    }
}

/// Every place `target` is written in the project's addons.
pub fn references(
    workspace: &EditorWorkspace,
    project: &Project,
    target: &Target,
) -> Vec<Location> {
    let mut locations = Vec::new();
    for file in files_with(workspace, project, target) {
        let url = workspace.to_url(&file.path);
        let index = LineIndex::new(&file.text);
        locations.extend(file.ranges.iter().map(|range| Location {
            uri: url.clone(),
            range: index.range(range),
        }));
    }
    locations
}

/// A file a name is written in, and where
pub struct FileWith {
    pub path: WorkspacePath,
    pub text: String,
    pub ranges: Vec<Range<usize>>,
}

/// Every file of the project's addons that `target` is written in.
pub fn files_with(
    workspace: &EditorWorkspace,
    project: &Project,
    target: &Target,
) -> Vec<FileWith> {
    let mut found = Vec::new();
    for (file, path) in project_files(workspace) {
        let Some(text) = FileCache::get()
            .text(&workspace.to_url(&path))
            .or_else(|| fs_err::read_to_string(&file).ok())
        else {
            continue;
        };
        let context = project.context(lint::addon_name(&path));
        let ranges = find(&text, &context)
            .into_iter()
            .filter(|(t, _)| t == target)
            .map(|(_, range)| range)
            .collect::<Vec<_>>();
        if !ranges.is_empty() {
            found.push(FileWith { path, text, ranges });
        }
    }
    found
}

/// Every SQF and config file of the project's addons, on disk and in the
/// workspace.
pub fn project_files(workspace: &EditorWorkspace) -> Vec<(PathBuf, WorkspacePath)> {
    let mut files = Vec::new();
    for folder in ["addons", "optionals"] {
        source_files(&workspace.root_disk().join(folder), &mut files);
    }
    files
        .into_iter()
        .filter_map(|file| {
            let relative = file.strip_prefix(workspace.root_disk()).ok()?;
            let relative = relative.to_string_lossy().replace('\\', "/");
            let path = workspace.root().join(relative).ok()?;
            Some((file, path))
        })
        .collect()
}

/// The name under the cursor in `url`, and what's needed to look it up.
async fn under_cursor(
    url: &Url,
    position: Position,
) -> Option<(EditorWorkspace, WorkspacePath, Project, Target, String)> {
    Language::from_url(url)?;
    let text = FileCache::get().text(url)?;
    let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
    let source = workspace.join_url(url).ok()?;
    let project = Project::of(&workspace);
    let offset = text::offset_at(&text, position);
    let (target, _) = at(&text, offset, &project.context(lint::addon_name(&source)))?;
    Some((workspace, source, project, target, text))
}

/// Every reference to the function or global variable under the cursor,
/// across the project. A function's file is its declaration.
pub async fn references_at(
    url: &Url,
    position: Position,
    include_declaration: bool,
) -> Option<Vec<Location>> {
    let (workspace, source, project, target, _) = under_cursor(url, position).await?;
    let mut locations = Vec::new();
    if include_declaration
        && target.kind == Kind::Function
        && let Some(path) = functions::file(&workspace, &source, &target.addon, &target.name)
    {
        locations.push(Location {
            uri: workspace.to_url(&path),
            range: LspRange::default(),
        });
    }
    locations.extend(references(&workspace, &project, &target));
    Some(locations)
}

/// Every place in `url` the function or global variable under the cursor
/// is written.
pub async fn highlight_at(url: &Url, position: Position) -> Option<Vec<DocumentHighlight>> {
    let (_, source, project, target, text) = under_cursor(url, position).await?;
    let index = LineIndex::new(&text);
    Some(
        find(&text, &project.context(lint::addon_name(&source)))
            .into_iter()
            .filter(|(t, _)| *t == target)
            .map(|(_, range)| DocumentHighlight {
                range: index.range(&range),
                kind: Some(DocumentHighlightKind::TEXT),
            })
            .collect(),
    )
}

/// Every SQF and config source file under `dir`.
fn source_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs_err::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            source_files(&path, out);
        } else if Language::from_path(&path.to_string_lossy()).is_some() {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Context, Kind, Project, Target, at, find, references};
    use crate::workspace::tests::fixture;

    fn context(addons: &[String]) -> Context<'_> {
        Context {
            addon: Some("main"),
            prefix: Some("ace"),
            addons,
        }
    }

    fn targets(text: &str) -> Vec<(Kind, String, String, &str)> {
        let addons = [
            "main".to_string(),
            "medical".to_string(),
            "medical_ai".to_string(),
        ];
        find(text, &context(&addons))
            .into_iter()
            .map(|(t, r)| (t.kind, t.addon, t.name, &text[r]))
            .collect()
    }

    #[test]
    fn resolves_every_form() {
        let f = |a: &str, n: &str, s| (Kind::Function, a.to_string(), n.to_string(), s);
        let v = |a: &str, n: &str, s| (Kind::Variable, a.to_string(), n.to_string(), s);
        assert_eq!(
            targets("FUNC(go) QFUNC(go) EFUNC(medical, go) ace_medical_fnc_Go PREP(go)"),
            vec![
                f("main", "go", "FUNC(go)"),
                f("main", "go", "QFUNC(go)"),
                f("medical", "go", "EFUNC(medical, go)"),
                f("medical", "go", "ace_medical_fnc_Go"),
                f("main", "go", "PREP(go)"),
            ]
        );
        assert_eq!(
            targets("GVAR(x) QQGVAR(x) QEGVAR(medical,x) ace_medical_ai_x"),
            vec![
                v("main", "x", "GVAR(x)"),
                v("main", "x", "QQGVAR(x)"),
                v("medical", "x", "QEGVAR(medical,x)"),
                v("medical_ai", "x", "ace_medical_ai_x"),
            ]
        );
    }

    #[test]
    fn ignores_names_that_are_not_the_projects() {
        assert_eq!(
            targets("cba_main_fnc_x ace_unknown_x ace_main_ hint"),
            vec![]
        );
        // `EFUNC` needs both an addon and a name
        assert_eq!(targets("EFUNC(main)"), vec![]);
    }

    #[test]
    fn name_under_cursor() {
        let addons = ["main".to_string()];
        let text = "a = 1;\n[] call FUNC(go); GVAR(x) = 2;";
        let offset = text.find("GVAR").expect("in text") + 2;
        let (target, range) = at(text, offset, &context(&addons)).expect("a name");
        assert_eq!(target, Target::new(Kind::Variable, "main", "x"));
        assert_eq!(&text[range], "GVAR(x)");
        assert!(at(text, 2, &context(&addons)).is_none());
    }

    #[test]
    fn references_across_files() {
        let workspace = fixture("project");
        let project = Project::of(&workspace);
        let target = Target::new(Kind::Function, "valid", "doThing");
        let mut found = references(&workspace, &project, &target)
            .into_iter()
            .map(|l| {
                l.uri
                    .path()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect::<Vec<_>>();
        found.sort();
        assert_eq!(found, vec!["macros.sqf", "macros.sqf"]);
    }
}
