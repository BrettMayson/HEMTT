//! Keeps a shared [`SourceDatabase`] in sync with open editor buffers.
//!
//! This is the single place where LSP `didOpen`/`didChange`/`didClose`
//! events become overlay updates. Every part of the language server that
//! needs to preprocess or parse a file (config lints, sqf lints, sqf
//! compile preview, ...) should go through [`SourceSync::database`] /
//! [`hemtt_preprocessor::Processor::run_with_sources`] rather than
//! [`hemtt_preprocessor::Processor::run`], so that unsaved buffer content is
//! always what gets analyzed, without ever touching the on-disk workspace.

use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicU64, Ordering},
};

use dashmap::DashMap;
use hemtt_workspace::{FileId, SourceDatabase, WorkspacePath};
use tracing::warn;
use url::Url;

use crate::workspace::EditorWorkspaces;

#[derive(Clone)]
pub struct SourceSync {
    sources: SourceDatabase,
    /// Cache of previously resolved `Url -> (WorkspacePath, FileId)`, so
    /// repeated edits to the same open buffer don't need to re-guess its
    /// workspace on every keystroke.
    resolved: Arc<DashMap<Url, (WorkspacePath, FileId)>>,
    /// Strictly monotonic overlay version counter (starts at `1` so overlay
    /// versions never collide with `SourceOrigin::Workspace`'s version `0`,
    /// never reset across `didSave`, and never repeat after close/reopen).
    next_version: Arc<AtomicU64>,
}

impl SourceSync {
    pub fn get() -> Self {
        static SINGLETON: LazyLock<SourceSync> = LazyLock::new(SourceSync::new);
        (*SINGLETON).clone()
    }

    fn new() -> Self {
        Self {
            sources: SourceDatabase::new(),
            resolved: Arc::new(DashMap::new()),
            next_version: Arc::new(AtomicU64::new(1)),
        }
    }

    #[must_use]
    /// The shared, overlay-aware source database. Pass this to
    /// [`hemtt_preprocessor::Processor::run_with_sources`] wherever a
    /// `WorkspacePath` would otherwise be preprocessed from disk.
    pub fn database(&self) -> SourceDatabase {
        self.sources.clone()
    }

    /// Resolve a `Url` to its `(WorkspacePath, FileId)` in the shared
    /// [`SourceDatabase`], retrying briefly if the owning workspace hasn't
    /// been registered yet.
    pub async fn resolve(&self, url: &Url) -> Option<(WorkspacePath, FileId)> {
        if let Some(entry) = self.resolved.get(url) {
            return Some(entry.clone());
        }
        let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
        let path = workspace.join_url(url).ok()?;
        let id = self.sources.file_id(&path);
        self.resolved.insert(url.clone(), (path.clone(), id));
        Some((path, id))
    }

    /// Update the overlay for `url` with the current full buffer content,
    /// keeping the underlying workspace/VFS untouched.
    ///
    /// Assigns a strictly monotonic version (`>= 1`) whenever the normalized
    /// content differs from the existing overlay (or no overlay exists yet).
    /// No-op updates (such as a `didSave` repeating unchanged buffer content)
    /// keep the current version so memoized queries downstream (see
    /// [`SourceDatabase::get_or_parse`]) stay valid.
    pub async fn on_change(&self, url: &Url, content: &str) {
        let Some((_, id)) = self.resolve(url).await else {
            warn!("SourceSync: failed to resolve workspace for {url}");
            return;
        };
        self.set_overlay_if_changed(id, content);
    }

    fn set_overlay_if_changed(&self, id: FileId, content: &str) {
        let normalized = content.replace('\r', "");
        if self.sources.has_overlay(id)
            && self
                .sources
                .source(id)
                .is_ok_and(|snap| snap.content().as_ref() == normalized)
        {
            return;
        }
        let version = self.next_version.fetch_add(1, Ordering::Relaxed);
        self.sources.set_overlay(id, normalized, version);
    }

    /// Remove the overlay for `url` (the buffer was closed), falling back
    /// to the workspace/VFS content on subsequent reads.
    pub fn on_close(&self, url: &Url) {
        if let Some((_, (_, id))) = self.resolved.remove(url) {
            self.sources.clear_overlay(id);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use hemtt_workspace::Workspace;

    use super::SourceSync;

    #[test]
    fn overlay_versions_are_monotonic_and_never_zero() {
        let workspace = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .unwrap();
        let path = workspace.join("test.sqf").unwrap();
        let sync = SourceSync::new();
        let id = sync.sources.file_id(&path);

        sync.set_overlay_if_changed(id, "private _x = 1;\n");
        let v1 = sync.sources.source(id).unwrap().version();
        assert!(v1 >= 1);

        // Identical content (e.g. didSave without edits) keeps version unchanged
        sync.set_overlay_if_changed(id, "private _x = 1;\r\n");
        let v_same = sync.sources.source(id).unwrap().version();
        assert_eq!(v_same, v1);

        // Changed content bumps monotonically
        sync.set_overlay_if_changed(id, "private _x = 2;\n");
        let v2 = sync.sources.source(id).unwrap().version();
        assert!(v2 > v1);

        // Clearing and reopening still yields a strictly newer version
        sync.sources.clear_overlay(id);
        sync.set_overlay_if_changed(id, "private _x = 1;\n");
        let v3 = sync.sources.source(id).unwrap().version();
        assert!(v3 > v2);
    }
}
