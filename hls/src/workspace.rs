use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use hemtt_common::config::{PDriveOption, ProjectConfig};
use hemtt_workspace::{LayerType, Workspace, WorkspacePath};
use tokio::sync::Notify;
use tower_lsp::lsp_types::{DidChangeWorkspaceFoldersParams, WorkspaceFolder};
use tracing::debug;
use url::Url;

use crate::{config::ConfigAnalyzer, sqf::SqfAnalyzer};

/// Safety-net timeout for [`EditorWorkspaces::guess_workspace_retry`]. A
/// workspace is expected to be registered almost immediately, so this only
/// guards against a folder that never gets added (e.g. a client bug), rather
/// than acting as a polling interval.
const WORKSPACE_REGISTRATION_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct EditorWorkspaces {
    workspaces: Arc<RwLock<HashMap<Url, EditorWorkspace>>>,
    /// Notified whenever a workspace folder is added, so callers resolving a
    /// `Url` that arrived just before its owning workspace was registered
    /// can wake up immediately instead of polling.
    added: Arc<Notify>,
    initialized: Arc<AtomicBool>,
}

impl EditorWorkspaces {
    pub fn get() -> Self {
        static SINGLETON: LazyLock<EditorWorkspaces> = LazyLock::new(|| EditorWorkspaces {
            workspaces: Arc::new(RwLock::new(HashMap::new())),
            added: Arc::new(Notify::new()),
            initialized: Arc::new(AtomicBool::new(false)),
        });
        (*SINGLETON).clone()
    }

    pub fn initialize(&self, folders: Vec<WorkspaceFolder>) {
        let mut workspaces = self
            .workspaces
            .write()
            .expect("Failed to lock workspaces for writing");
        for folder in folders {
            debug!("adding workspace {}", folder.uri);
            self.add(&folder, &mut workspaces);
        }
    }

    #[allow(clippy::significant_drop_tightening)]
    pub fn changed(&self, changes: DidChangeWorkspaceFoldersParams) {
        let mut workspaces = self
            .workspaces
            .write()
            .expect("Failed to lock workspaces for writing");
        for removed in changes.event.removed {
            if workspaces.contains_key(&removed.uri) {
                workspaces.remove(&removed.uri);
            }
        }
        for added in changes.event.added {
            if workspaces.contains_key(&added.uri) {
                workspaces.remove(&added.uri);
            }
            self.add(&added, &mut workspaces);
        }
    }

    /// The workspace folder holding `uri`, the innermost one when folders
    /// are nested.
    pub fn guess_workspace(&self, uri: &Url) -> Option<EditorWorkspace> {
        let path = decoded_path(uri)?;
        self.workspaces
            .read()
            .expect("Failed to lock workspaces for reading")
            .values()
            .filter(|workspace| is_within(&path, &workspace.folder_path))
            .max_by_key(|workspace| workspace.folder_path.len())
            .cloned()
    }

    /// Like [`Self::guess_workspace`], but while the client hasn't yet
    /// reported its workspace folders, waits for them first. Once it has, a
    /// file outside every folder is answered straight away, rather than
    /// stalling the request it came with.
    pub async fn guess_workspace_retry(&self, uri: &Url) -> Option<EditorWorkspace> {
        loop {
            // Subscribe before checking so an `add()` that happens between
            // the check and the wait below is never missed.
            let added = self.added.notified();
            if let Some(workspace) = self.guess_workspace(uri) {
                return Some(workspace);
            }
            if self.initialized.load(Ordering::SeqCst) {
                return None;
            }
            if tokio::time::timeout(WORKSPACE_REGISTRATION_TIMEOUT, added)
                .await
                .is_err()
            {
                return None;
            }
        }
    }

    /// Every open workspace folder.
    pub fn all(&self) -> Vec<EditorWorkspace> {
        self.workspaces
            .read()
            .expect("Failed to lock workspaces for reading")
            .values()
            .cloned()
            .collect()
    }

    /// The client has reported its folders, so a file outside all of them
    /// is outside for good.
    pub fn mark_initialized(&self) {
        self.initialized.store(true, Ordering::SeqCst);
        self.added.notify_waiters();
    }

    fn add(&self, added: &WorkspaceFolder, workspaces: &mut HashMap<Url, EditorWorkspace>) {
        debug!("adding workspace {}", added.uri);
        let Some(workspace) = EditorWorkspace::new(added) else {
            debug!("failed to add workspace {}", added.uri);
            return;
        };
        workspaces.insert(added.uri.clone(), workspace.clone());
        self.added.notify_waiters();
        let config_workspace = workspace.clone();
        tokio::spawn(async move {
            ConfigAnalyzer::get().workspace_added(&config_workspace);
        });
        tokio::spawn(async move {
            SqfAnalyzer::get().workspace_added(&workspace);
        });
    }
}

#[derive(Clone)]
pub struct EditorWorkspace {
    root: PathBuf,
    url: Url,
    /// The percent-decoded path of `url`, for matching other URLs against
    folder_path: String,
    workspace: WorkspacePath,
    /// `.hemtt/project.toml`, read on first use and kept until it changes.
    /// Shared by every clone of this workspace.
    config: Arc<Mutex<CachedConfig>>,
}

enum CachedConfig {
    Unread,
    /// `None` when there is no config, or it can't be read
    Read(Option<Arc<ProjectConfig>>),
}

/// A workspace is its folder.
impl PartialEq for EditorWorkspace {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
    }
}

impl Eq for EditorWorkspace {}

impl std::hash::Hash for EditorWorkspace {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.url.hash(state);
    }
}

impl EditorWorkspace {
    pub fn new(folder: &WorkspaceFolder) -> Option<Self> {
        if folder.uri.scheme() != "file" {
            return None;
        }
        let Ok(root) = folder.uri.to_file_path() else {
            debug!("failed to decode workspace url {}", folder.uri);
            return None;
        };
        let folder_path = decoded_path(&folder.uri)?;
        let mut builder = Workspace::builder().physical(&root, LayerType::Source);
        let include = root.join("include");
        if include.is_dir() {
            builder = builder.physical(&include, LayerType::Include);
        }
        let Ok(workspace) = builder.finish(None, true, &PDriveOption::Disallow) else {
            return None;
        };
        Some(Self {
            workspace,
            url: folder.uri.clone(),
            folder_path,
            root,
            config: Arc::new(Mutex::new(CachedConfig::Unread)),
        })
    }

    pub fn join_url(&self, url: &Url) -> Result<WorkspacePath, String> {
        let path = decoded_path(url).ok_or("URL is not a valid path")?;
        if !is_within(&path, &self.folder_path) {
            return Err("URL is not in workspace".to_string());
        }
        let relative = &path[self.folder_path.trim_end_matches('/').len()..];
        self.workspace.join(relative).map_err(|e| format!("{e}"))
    }

    pub fn to_url(&self, path: &WorkspacePath) -> Url {
        let include = path.is_include();
        // trim the workspace path
        let path = path
            .as_str()
            .strip_prefix(self.workspace.as_str())
            .expect("Failed to strip workspace prefix from path");
        let path = path.replace('\\', "/");
        // url encode the path
        let path = urlencoding::encode(&path);
        let path = path.replace("%2F", "/");
        let mut url = self.url.clone();
        url.set_path(
            format!(
                "{}{}{}",
                url.path(),
                if include { "/include" } else { "" },
                path
            )
            .as_str(),
        );
        url
    }

    pub const fn root(&self) -> &WorkspacePath {
        &self.workspace
    }

    pub const fn root_disk(&self) -> &PathBuf {
        &self.root
    }

    /// The project's configuration, if it has one that can be read.
    pub fn config(&self) -> Option<Arc<ProjectConfig>> {
        let mut cached = self.config.lock().expect("config lock poisoned");
        if let CachedConfig::Read(config) = &*cached {
            return config.clone();
        }
        let config = self.read_config().map(Arc::new);
        *cached = CachedConfig::Read(config.clone());
        config
    }

    /// Read the configuration again on next use, after it changed.
    pub fn reload_config(&self) {
        *self.config.lock().expect("config lock poisoned") = CachedConfig::Unread;
    }

    fn read_config(&self) -> Option<ProjectConfig> {
        let path = self.root.join(".hemtt").join("project.toml");
        if path.is_file() {
            match ProjectConfig::from_file(&path) {
                Ok(config) => Some(config),
                Err(e) => {
                    debug!("failed to load config: {:?}", e);
                    None
                }
            }
        } else {
            debug!("no config found at {:?}", path);
            None
        }
    }

    pub const fn url(&self) -> &Url {
        &self.url
    }
}

/// The percent-decoded path of a URL, as compared between URLs. Windows
/// drive letters are case-insensitive and clients disagree on their case and
/// on whether the colon is encoded, so they are normalised.
fn decoded_path(url: &Url) -> Option<String> {
    let path = urlencoding::decode(url.path()).ok()?.into_owned();
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        return Some(format!(
            "/{}{}",
            path[1..2].to_ascii_lowercase(),
            &path[2..]
        ));
    }
    Some(path)
}

/// `true` when `path` is `folder` or inside it, by whole path segments, so
/// `/mods/ace2` is not inside `/mods/ace`.
fn is_within(path: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('/');
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
pub mod tests {
    use tower_lsp::lsp_types::WorkspaceFolder;
    use url::Url;

    use super::EditorWorkspace;

    /// Path to a fixture folder under `hls/tests/fixtures/`.
    pub fn fixture_path(name: &str) -> std::path::PathBuf {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name);
        assert!(root.is_dir(), "missing fixture {}", root.display());
        root
    }

    /// Open a fixture folder under `hls/tests/fixtures/` as an editor workspace.
    pub fn fixture(name: &str) -> EditorWorkspace {
        let root = fixture_path(name);
        EditorWorkspace::new(&WorkspaceFolder {
            uri: Url::from_directory_path(&root).expect("failed to build fixture url"),
            name: name.to_string(),
        })
        .expect("failed to open fixture workspace")
    }

    #[test]
    fn to_url_round_trips() {
        let workspace = fixture("project");
        let path = workspace
            .root()
            .join("addons/valid/script.sqf")
            .expect("join");
        let url = workspace.to_url(&path);
        assert!(url.path().ends_with("/addons/valid/script.sqf"), "{url}");
        assert_eq!(workspace.join_url(&url).expect("join_url"), path);
    }

    #[test]
    fn within_matches_whole_segments() {
        assert!(super::is_within("/mods/ace/addons/x.sqf", "/mods/ace"));
        assert!(super::is_within("/mods/ace/addons/x.sqf", "/mods/ace/"));
        assert!(super::is_within("/mods/ace", "/mods/ace"));
        assert!(!super::is_within("/mods/ace2/addons/x.sqf", "/mods/ace"));
    }

    #[test]
    fn join_url_rejects_sibling_folder() {
        let workspace = fixture("project");
        let mut sibling = workspace.url().clone();
        let path = format!("{}2/addons/x.sqf", sibling.path().trim_end_matches('/'));
        sibling.set_path(&path);
        assert!(workspace.join_url(&sibling).is_err());
    }

    #[test]
    fn drive_letters_are_normalised() {
        let url = Url::parse("file:///C%3A/Mods/x.sqf").expect("url");
        assert_eq!(super::decoded_path(&url).as_deref(), Some("/c:/Mods/x.sqf"));
    }

    /// The config is read once and shared by every clone, until reloaded.
    #[test]
    fn config_is_cached_until_reloaded() {
        let workspace = fixture("project");
        let clone = workspace.clone();
        let first = workspace.config().expect("fixture has a project");
        assert!(std::sync::Arc::ptr_eq(
            &first,
            &clone.config().expect("cached")
        ));
        clone.reload_config();
        let second = workspace.config().expect("read again");
        assert!(!std::sync::Arc::ptr_eq(&first, &second));
        assert_eq!(second.prefix(), "fix");
    }

    /// Guards the `expect` in `to_url`, which is safe only while this is empty.
    #[test]
    fn workspace_root_is_the_empty_prefix() {
        assert_eq!(fixture("project").root().as_str(), "");
    }
}
