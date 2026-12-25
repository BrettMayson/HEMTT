//! Remembering what is on disk while it can't change

use std::{
    collections::HashMap,
    sync::{
        Arc, OnceLock, PoisonError, RwLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use vfs::VfsPath;

use crate::Workspace;

/// Every file of a phase looks for the same headers in the same folders. While this is held they are
/// only read once.
///
/// Files that are created with a [`WorkspacePath`](crate::WorkspacePath) are still found. Anything
/// else that changes files, like a hook, has to wait until this is dropped, what is remembered is
/// forgotten then. Files can change at any time in the language server, it has to use
/// [`WorkspacePath::hold_afresh`](crate::WorkspacePath::hold_afresh).
#[must_use = "nothing is remembered after it is dropped"]
pub struct HeldWorkspace(pub(crate) Arc<Workspace>);

impl HeldWorkspace {
    pub(crate) fn new(workspace: Arc<Workspace>, forget: bool) -> Self {
        let mut held = workspace
            .held
            .remembered
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let remembered = held.get_or_insert_default();
        remembered.holders += 1;
        if forget {
            remembered.folders.clear();
            remembered.files.clear();
            workspace.held.forgotten.fetch_add(1, Ordering::SeqCst);
        }
        drop(held);
        Self(workspace)
    }
}

impl Drop for HeldWorkspace {
    fn drop(&mut self) {
        let mut held = self
            .0
            .held
            .remembered
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(remembered) = held.as_mut() {
            remembered.holders -= 1;
            if remembered.holders == 0 {
                *held = None;
                self.0.held.forgotten.fetch_add(1, Ordering::SeqCst);
            }
        }
        drop(held);
    }
}

/// What was read since the workspace is held
#[derive(Debug, Default)]
pub struct Held {
    /// `None` when it isn't held
    remembered: RwLock<Option<Remembered>>,
    /// How often everything was forgotten, only changed while `remembered` is locked. What was
    /// being read at that time can be from before the change, and must not be remembered.
    forgotten: AtomicUsize,
}

#[derive(Debug, Default)]
struct Remembered {
    holders: usize,
    folders: HashMap<String, Option<Arc<Folder>>>,
    files: HashMap<String, Arc<str>>,
}

/// It is not a part of what a workspace is
impl PartialEq for Held {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Held {}

impl Held {
    fn get<T: Clone>(&self, find: impl FnOnce(&Remembered) -> Option<&T>) -> Option<T> {
        self.remembered
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .and_then(find)
            .cloned()
    }

    fn change(&self, change: impl FnOnce(&mut Remembered)) {
        if let Some(remembered) = self
            .remembered
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            change(remembered);
        }
    }

    /// Remember something, unless everything was forgotten since it started being read
    fn remember(&self, forgotten: usize, remember: impl FnOnce(&mut Remembered)) {
        self.change(|held| {
            if self.forgotten.load(Ordering::SeqCst) == forgotten {
                remember(held);
            }
        });
    }

    /// What is in a folder, `None` if it isn't one
    pub fn folder(&self, path: &VfsPath) -> Option<Arc<Folder>> {
        if let Some(folder) = self.get(|held| held.folders.get(path.as_str())) {
            return folder;
        }
        let forgotten = self.forgotten.load(Ordering::SeqCst);
        let folder = Folder::read(path).map(Arc::new);
        self.remember(forgotten, |held| {
            held.folders
                .insert(path.as_str().to_string(), folder.clone());
        });
        folder
    }

    /// The content of a file
    pub fn file<E>(
        &self,
        path: &VfsPath,
        read: impl FnOnce() -> Result<String, E>,
    ) -> Result<Arc<str>, E> {
        if let Some(content) = self.get(|held| held.files.get(path.as_str())) {
            return Ok(content);
        }
        let forgotten = self.forgotten.load(Ordering::SeqCst);
        let content: Arc<str> = Arc::from(read()?);
        self.remember(forgotten, |held| {
            held.files
                .insert(path.as_str().to_string(), content.clone());
        });
        Ok(content)
    }

    /// A file or folder was created
    pub fn created(&self, path: &VfsPath) {
        self.change(|held| {
            held.files.remove(path.as_str());
            held.folders.remove(path.as_str());
            held.folders.remove(path.parent().as_str());
        });
    }
}

/// The files and folders in a folder, by their names
#[derive(Debug, Default)]
pub struct Folder {
    exact: HashMap<String, Arc<Entry>>,
    lowercase: HashMap<String, Arc<Entry>>,
}

/// A file or folder in a [`Folder`]
#[derive(Debug)]
pub struct Entry {
    pub path: VfsPath,
    exists: OnceLock<bool>,
}

impl Entry {
    /// A link to something that is gone is in the folder, but doesn't exist
    pub fn exists(&self) -> Result<bool, vfs::VfsError> {
        if let Some(exists) = self.exists.get() {
            return Ok(*exists);
        }
        let exists = self.path.exists()?;
        Ok(*self.exists.get_or_init(|| exists))
    }
}

impl Folder {
    fn read(path: &VfsPath) -> Option<Self> {
        let mut folder = Self::default();
        for entry in path.read_dir().ok()? {
            let name = entry.filename();
            let entry = Arc::new(Entry {
                path: entry,
                exists: OnceLock::new(),
            });
            folder
                .lowercase
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| entry.clone());
            folder.exact.insert(name, entry);
        }
        Some(folder)
    }

    /// Finds an entry regardless of case, and if the case is different.
    ///
    /// The one with the same case is preferred, there can be both on some filesystems.
    pub fn find(&self, name: &str) -> Option<(&Arc<Entry>, bool)> {
        self.exact
            .get(name)
            .map(|entry| (entry, false))
            .or_else(|| {
                self.lowercase
                    .get(&name.to_ascii_lowercase())
                    .map(|entry| (entry, true))
            })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::{LayerType, Workspace, WorkspacePath};

    fn workspace(folder: &std::path::Path) -> WorkspacePath {
        Workspace::builder()
            .physical(&folder.to_path_buf(), LayerType::Source)
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .unwrap()
    }

    #[test]
    fn only_remembers_while_held() {
        let folder =
            std::env::temp_dir().join(format!("hemtt_held_workspace_{}", std::process::id()));
        fs_err::create_dir_all(&folder).unwrap();
        fs_err::write(folder.join("a.hpp"), "1").unwrap();
        let root = workspace(&folder);
        let find = |name: &str| root.locate(name).unwrap().map(|found| found.path);
        let content = || find("/a.hpp").unwrap().read_shared().unwrap();

        let held = root.hold();
        let also_held = root.hold();
        assert_eq!(&*content(), "1");
        assert!(find("/b.hpp").is_none());
        fs_err::write(folder.join("a.hpp"), "2").unwrap();
        fs_err::write(folder.join("b.hpp"), "").unwrap();
        drop(also_held);
        assert_eq!(&*content(), "1");
        assert!(find("/b.hpp").is_none());
        // created in the workspace, not only on disk
        root.join("c.hpp").unwrap().create_file().unwrap();
        assert!(find("/c.hpp").is_some());
        assert!(find("/C.hpp").is_some());

        drop(held);
        assert_eq!(&*content(), "2");
        assert!(find("/b.hpp").is_some());
        fs_err::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn holding_afresh_forgets_what_others_read() {
        let folder = std::env::temp_dir().join(format!("hemtt_held_afresh_{}", std::process::id()));
        fs_err::create_dir_all(&folder).unwrap();
        fs_err::write(folder.join("a.hpp"), "1").unwrap();
        let root = workspace(&folder);
        let content = || root.join("a.hpp").unwrap().read_shared().unwrap();

        let _held = root.hold_afresh();
        assert_eq!(&*content(), "1");
        assert!(root.locate("/b.hpp").unwrap().is_none());
        fs_err::write(folder.join("a.hpp"), "2").unwrap();
        fs_err::write(folder.join("b.hpp"), "").unwrap();
        let _afresh = root.hold_afresh();
        assert_eq!(&*content(), "2");
        assert!(root.locate("/b.hpp").unwrap().is_some());

        // changed while it was being read, the old content is not remembered
        let held = &root.workspace().held;
        let path = root.vfs().join("c.hpp").unwrap();
        let old = held.file::<()>(&path, || {
            drop(root.hold_afresh());
            Ok("old".to_string())
        });
        assert_eq!(&*old.unwrap(), "old");
        let new = held.file::<()>(&path, || Ok("new".to_string()));
        assert_eq!(&*new.unwrap(), "new");
        fs_err::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn link_to_nothing_is_not_found() {
        let folder = std::env::temp_dir().join(format!("hemtt_held_link_{}", std::process::id()));
        fs_err::create_dir_all(&folder).unwrap();
        fs_err::write(folder.join("a.hpp"), "").unwrap();
        fs_err::os::unix::fs::symlink(folder.join("a.hpp"), folder.join("link.hpp")).unwrap();
        fs_err::os::unix::fs::symlink(folder.join("gone.hpp"), folder.join("broken.hpp")).unwrap();
        let root = workspace(&folder);
        let find = |name: &str| root.locate(name).unwrap();
        for hold in [false, true] {
            let held = hold.then(|| root.hold());
            for _ in 0..2 {
                assert!(find("/link.hpp").is_some());
                assert!(find("/broken.hpp").is_none());
            }
            drop(held);
        }
        fs_err::remove_dir_all(&folder).unwrap();
    }
}
