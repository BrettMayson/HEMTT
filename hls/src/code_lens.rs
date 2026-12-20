//! How often a function is used, shown above its file and above its `PREP`.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use tower_lsp::lsp_types::{CodeLens, Command, Location, Range as LspRange};
use url::Url;

use crate::{
    call_hierarchy::{comments, is_use, target_of},
    files::FileCache,
    globals::{self, Kind, Project, Target},
    lexer::Language,
    lint,
    text::LineIndex,
    workspace::{EditorWorkspace, EditorWorkspaces},
};

/// The command of the extension that lists the uses
const SHOW_REFERENCES: &str = "hemtt.showReferences";

/// How long the uses are taken as current. The editor asks for every lens on
/// the screen at once, the project only has to be looked through for the first.
const FRESH: Duration = Duration::from_secs(1);

/// The function a lens is for, kept by the editor until the lens is shown
#[derive(Debug, Serialize, Deserialize)]
struct Data {
    uri: Url,
    addon: String,
    name: String,
}

/// Where the lenses of a file are. What they say is only worked out for the
/// ones that are shown, with [`resolve`].
pub async fn code_lenses(url: &Url) -> Option<Vec<CodeLens>> {
    Language::from_url(url)?;
    let text = FileCache::get().text(url)?;
    let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
    Some(unresolved(&workspace, url, &text))
}

pub fn resolve(mut lens: CodeLens) -> CodeLens {
    let data = lens
        .data
        .clone()
        .and_then(|data| serde_json::from_value::<Data>(data).ok());
    if let Some(data) = data
        && let Some(workspace) = EditorWorkspaces::get().guess_workspace(&data.uri)
    {
        let target = Target::new(Kind::Function, &data.addon, &data.name);
        let uses = uses(&workspace, &target);
        lens.command = Some(command(&data.uri, lens.range, &uses));
    }
    lens
}

fn unresolved(workspace: &EditorWorkspace, url: &Url, text: &str) -> Vec<CodeLens> {
    let Ok(path) = workspace.join_url(url) else {
        return Vec::new();
    };
    let lens = |target: Target, range| CodeLens {
        range,
        command: None,
        data: serde_json::to_value(Data {
            uri: url.clone(),
            addon: target.addon,
            name: target.name,
        })
        .ok(),
    };
    let mut lenses = Vec::new();
    if let Some(target) = target_of(&path) {
        lenses.push(lens(target, LspRange::default()));
    }
    if text.contains("PREP") {
        let project = Project::of(workspace);
        let comments = comments(&path, text);
        let index = LineIndex::new(text);
        lenses.extend(
            globals::find(text, &project.context(lint::addon_name(&path)))
                .into_iter()
                .filter(|(_, range)| {
                    text[range.clone()].starts_with("PREP")
                        && !comments.iter().any(|c| c.contains(&range.start))
                })
                .map(|(target, range)| lens(target, index.range(&range))),
        );
    }
    lenses
}

fn command(uri: &Url, range: LspRange, uses: &[Location]) -> Command {
    let title = match uses.len() {
        0 => "not used in this project".to_string(),
        1 => "1 use".to_string(),
        count => format!("{count} uses"),
    };
    if uses.is_empty() {
        // a command without a name is shown as text that can't be clicked
        return Command::new(title, String::new(), None);
    }
    let arguments = serde_json::to_value(uri)
        .and_then(|uri| {
            Ok(vec![
                uri,
                serde_json::to_value(range.start)?,
                serde_json::to_value(uses)?,
            ])
        })
        .ok();
    Command::new(title, SHOW_REFERENCES.to_string(), arguments)
}

/// What a file was when it was read: the content of an open one, as that
/// isn't on disk yet, or else when it was changed and its size
#[derive(Debug, PartialEq, Eq)]
enum Stamp {
    Open(u64),
    Disk(Option<SystemTime>, u64),
}

struct IndexedFile {
    stamp: Stamp,
    uses: Vec<(Target, Location)>,
}

#[derive(Default)]
struct Index {
    checked: Option<Instant>,
    /// Names are split into addon and name by the addons that exist, so a new
    /// addon or prefix changes what the files say
    project: (Option<String>, Vec<String>),
    files: HashMap<PathBuf, IndexedFile>,
}

type Indexes = HashMap<EditorWorkspace, Arc<Mutex<Index>>>;

/// Every use of `target` in the project
fn uses(workspace: &EditorWorkspace, target: &Target) -> Vec<Location> {
    static INDEXES: LazyLock<Mutex<Indexes>> = LazyLock::new(Mutex::default);
    let index = INDEXES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(workspace.clone())
        .or_default()
        .clone();
    let mut index = index.lock().unwrap_or_else(PoisonError::into_inner);
    if index.checked.is_none_or(|at| at.elapsed() > FRESH) {
        index.update(workspace);
        index.checked = Some(Instant::now());
    }
    index.uses(target)
}

impl Index {
    fn uses(&self, target: &Target) -> Vec<Location> {
        let mut uses = self
            .files
            .values()
            .flat_map(|file| &file.uses)
            .filter(|(used, _)| used == target)
            .map(|(_, location)| location.clone())
            .collect::<Vec<_>>();
        uses.sort_by(|a, b| (&a.uri, a.range.start).cmp(&(&b.uri, b.range.start)));
        uses
    }

    /// Read the files that changed since the last time
    fn update(&mut self, workspace: &EditorWorkspace) {
        let project = Project::of(workspace);
        let known = (project.prefix.clone(), project.addons.clone());
        if known != self.project {
            self.files.clear();
            self.project = known;
        }
        let mut before = std::mem::take(&mut self.files);
        for (file, path) in globals::project_files(workspace) {
            let url = workspace.to_url(&path);
            let open = FileCache::get().text(&url);
            let stamp = if let Some(text) = &open {
                let mut hasher = DefaultHasher::new();
                text.hash(&mut hasher);
                Stamp::Open(hasher.finish())
            } else if let Ok(meta) = fs_err::metadata(&file) {
                Stamp::Disk(meta.modified().ok(), meta.len())
            } else {
                continue;
            };
            if let Some(known) = before.remove(&file)
                && known.stamp == stamp
            {
                self.files.insert(file, known);
                continue;
            }
            let Some(text) = open.or_else(|| fs_err::read_to_string(&file).ok()) else {
                continue;
            };
            let comments = comments(&path, &text);
            let index = LineIndex::new(&text);
            let uses = globals::find(&text, &project.context(lint::addon_name(&path)))
                .into_iter()
                .filter(|(target, range)| {
                    target.kind == Kind::Function && is_use(&text, &comments, range)
                })
                .map(|(target, range)| {
                    let location = Location::new(url.clone(), index.range(&range));
                    (target, location)
                })
                .collect();
            self.files.insert(file, IndexedFile { stamp, uses });
        }
    }
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::Range as LspRange;
    use url::Url;

    use super::{Index, Target, command, unresolved};
    use crate::{
        globals::Kind,
        workspace::{EditorWorkspace, tests::fixture},
    };

    fn url(workspace: &EditorWorkspace, path: &str) -> Url {
        workspace.to_url(&workspace.root().join(path).expect("join"))
    }

    #[test]
    fn above_functions() {
        let workspace = fixture("project");
        let lenses = |path, text| unresolved(&workspace, &url(&workspace, path), text);
        let function = lenses("addons/valid/functions/fnc_doThing.sqf", "");
        assert_eq!(function.len(), 1);
        assert_eq!(function[0].range, LspRange::default());
        assert_eq!(
            function[0].data.as_ref().expect("has data")["name"],
            "dothing"
        );
        assert_eq!(
            lenses("addons/valid/script.sqf", "[] call FUNC(a);"),
            vec![]
        );
    }

    #[test]
    fn above_preps() {
        let workspace = fixture("project");
        let lenses = unresolved(
            &workspace,
            &url(&workspace, "addons/valid/XEH_PREP.hpp"),
            "PREP(doThing);\n// PREP(old);\nPREP(other);",
        );
        let lines = lenses.iter().map(|lens| lens.range.start.line);
        assert_eq!(lines.collect::<Vec<_>>(), vec![0, 2]);
    }

    #[test]
    fn counts_uses() {
        let workspace = fixture("project");
        let mut index = Index::default();
        // the second time nothing has changed
        for _ in 0..2 {
            index.update(&workspace);
            let uses = |name| index.uses(&Target::new(Kind::Function, "valid", name));
            let lines = uses("doThing").into_iter().map(|u| u.range.start.line);
            assert_eq!(lines.collect::<Vec<_>>(), vec![2, 3]);
            assert_eq!(uses("other"), vec![]);
        }
    }

    #[test]
    fn titles() {
        let workspace = fixture("project");
        let mut index = Index::default();
        index.update(&workspace);
        let uses = index.uses(&Target::new(Kind::Function, "valid", "doThing"));
        let uri = url(&workspace, "addons/valid/functions/fnc_doThing.sqf");
        let title = |uses| command(&uri, LspRange::default(), uses).title;
        assert_eq!(title(&uses), "2 uses");
        assert_eq!(title(&uses[..1]), "1 use");
        assert_eq!(title(&[]), "not used in this project");
    }
}
