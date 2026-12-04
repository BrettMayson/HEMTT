//! Collects diagnostics from every analyzer and publishes them per file.
//!
//! LSP `publishDiagnostics` replaces *all* of a file's diagnostics, so the
//! config and sqf analyzers can't publish independently: a header such as
//! `script_component.hpp` is checked by both, and whichever published last
//! would wipe the other's results. Instead each check stores its results
//! under its own key, and [`DiagManager::sync`] publishes the union of every
//! key for each file that changed.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};

use dashmap::DashMap;
use tokio::sync::Mutex;
use tower_lsp::{Client, lsp_types::Diagnostic};
use url::Url;

#[derive(Clone)]
pub struct DiagManager {
    client: Client,
    /// `(key, file) -> diagnostics`, where a key is one checked unit, such as
    /// `sqf:/addons/main/fnc_a.sqf`
    current: Arc<DashMap<(String, Url), Vec<Diagnostic>>>,
    /// What was last sent for each file, so unchanged files aren't resent
    /// and files that became clean are cleared
    published: Arc<Mutex<HashMap<Url, Vec<Diagnostic>>>>,
}

static SINGLETON: OnceLock<DiagManager> = OnceLock::new();

impl DiagManager {
    pub fn get() -> Option<Self> {
        SINGLETON.get().cloned()
    }

    pub fn init(client: Client) {
        let _ = SINGLETON.set(Self {
            client,
            current: Arc::new(DashMap::new()),
            published: Arc::new(Mutex::new(HashMap::new())),
        });
    }

    pub fn set_current(&self, key: String, url: &Url, diags: Vec<Diagnostic>) {
        self.current.insert((key, url.clone()), diags);
    }

    /// Forget everything stored under `key`.
    pub fn clear_current(&self, key: &str) {
        self.current.retain(|k, _| k.0 != key);
    }

    /// Publish every file whose diagnostics changed since the last sync.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "the lock is held across the sends on purpose"
    )]
    pub async fn sync(&self) {
        let mut by_file: HashMap<Url, Vec<Diagnostic>> = HashMap::new();
        for entry in self.current.iter() {
            by_file
                .entry(entry.key().1.clone())
                .or_default()
                .extend(entry.value().iter().cloned());
        }
        for diags in by_file.values_mut() {
            dedup(diags);
        }
        // held across the sends, so two syncs can't interleave and leave a
        // file showing the older of the two
        let mut published = self.published.lock().await;
        let stale = published
            .keys()
            .filter(|url| !by_file.contains_key(*url))
            .cloned()
            .collect::<HashSet<_>>();
        for url in stale {
            published.remove(&url);
            self.client.publish_diagnostics(url, Vec::new(), None).await;
        }
        for (url, diags) in by_file {
            if published.get(&url) == Some(&diags) {
                continue;
            }
            published.insert(url.clone(), diags.clone());
            self.client.publish_diagnostics(url, diags, None).await;
        }
    }

    /// Sync in the background, once whatever is running now finishes.
    pub fn sync_later() {
        if let Some(manager) = Self::get() {
            tokio::spawn(async move { manager.sync().await });
        }
    }
}

/// The same header checked as part of two addons reports the same problem
/// twice; show it once.
fn dedup(diags: &mut Vec<Diagnostic>) {
    let mut seen = Vec::with_capacity(diags.len());
    diags.retain(|diag| {
        if seen.contains(diag) {
            false
        } else {
            seen.push(diag.clone());
            true
        }
    });
    diags.sort_by_key(|diag| diag.range.start);
}
