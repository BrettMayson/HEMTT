use std::{
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
};

use tokio::sync::mpsc;
use tower_lsp::{Client, lsp_types::Diagnostic};
use url::Url;

type PublishFn =
    Arc<dyn Fn(Url, Vec<Diagnostic>) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

enum WorkerMessage {
    Publish(Vec<(Url, Vec<Diagnostic>)>),
    #[cfg(test)]
    Flush(tokio::sync::oneshot::Sender<()>),
}

#[derive(Clone)]
pub struct DiagManager {
    worker: Arc<DiagWorker>,
}

static SINGLETON: OnceLock<DiagManager> = OnceLock::new();

impl DiagManager {
    pub fn get() -> Option<Self> {
        SINGLETON.get().cloned()
    }

    pub fn init(client: Client) {
        let _ = SINGLETON.get_or_init(|| Self {
            worker: DiagWorker::new(client),
        });
    }

    #[cfg(test)]
    fn with_publisher(publisher: PublishFn) -> Self {
        Self {
            worker: DiagWorker::with_publisher(publisher),
        }
    }

    #[allow(dead_code)]
    pub fn current(&self, scope: &str, url: &Url) -> Option<Vec<Diagnostic>> {
        self.worker.current(scope, url)
    }

    pub fn set_current(&self, scope: String, url: &Url, diags: Vec<Diagnostic>) {
        self.worker.set_current(scope, url, diags);
    }

    pub fn clear_current(&self, scope: &str) {
        self.worker.clear_current(scope);
    }

    pub fn sync(&self, scope: &str) {
        self.worker.sync(scope);
    }

    #[cfg(test)]
    async fn flush(&self) {
        self.worker.flush().await;
    }
}

struct DiagState {
    last_touched: HashMap<String, HashSet<Url>>,
    current: HashMap<(String, Url), Vec<Diagnostic>>,
    tx: mpsc::UnboundedSender<WorkerMessage>,
}

pub struct DiagWorker {
    state: Mutex<DiagState>,
}

fn scope_matches(key: &str, scope: &str) -> bool {
    key == scope
        || key
            .strip_prefix(scope)
            .is_some_and(|rest| rest.starts_with(':'))
}

impl DiagWorker {
    fn new(client: Client) -> Arc<Self> {
        Self::with_publisher(Arc::new(move |url, diags| {
            let client = client.clone();
            Box::pin(async move {
                client.publish_diagnostics(url, diags, None).await;
            })
        }))
    }

    fn with_publisher(publisher: PublishFn) -> Arc<Self> {
        let (tx, mut rx) = mpsc::unbounded_channel::<WorkerMessage>();
        tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                match msg {
                    WorkerMessage::Publish(batch) => {
                        for (url, diags) in batch {
                            publisher(url, diags).await;
                        }
                    }
                    #[cfg(test)]
                    WorkerMessage::Flush(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        Arc::new(Self {
            state: Mutex::new(DiagState {
                last_touched: HashMap::new(),
                current: HashMap::new(),
                tx,
            }),
        })
    }

    #[allow(dead_code)]
    pub fn current(&self, scope: &str, url: &Url) -> Option<Vec<Diagnostic>> {
        self.state
            .lock()
            .expect("DiagManager poisoned")
            .current
            .get(&(scope.to_string(), url.clone()))
            .cloned()
    }

    pub fn set_current(&self, scope: String, url: &Url, diags: Vec<Diagnostic>) {
        let mut state = self.state.lock().expect("DiagManager poisoned");
        if diags.is_empty() {
            state.current.remove(&(scope, url.clone()));
        } else {
            state.current.insert((scope, url.clone()), diags);
        }
    }

    pub fn clear_current(&self, scope: &str) {
        self.state
            .lock()
            .expect("DiagManager poisoned")
            .current
            .retain(|k, _| !scope_matches(&k.0, scope));
    }

    pub fn sync(&self, scope: &str) {
        let mut state = self.state.lock().expect("DiagManager poisoned");
        let touched: HashSet<Url> = state
            .current
            .keys()
            .filter(|(k, _)| scope_matches(k, scope))
            .map(|(_, url)| url.clone())
            .collect();
        let last_touched = state
            .last_touched
            .insert(scope.to_string(), touched.clone())
            .unwrap_or_default();
        let affected: HashSet<Url> = touched.union(&last_touched).cloned().collect();
        if affected.is_empty() {
            return;
        }

        let mut by_url: HashMap<Url, Vec<(&String, &[Diagnostic])>> =
            affected.into_iter().map(|url| (url, Vec::new())).collect();
        for ((key_scope, url), diags) in &state.current {
            if let Some(entries) = by_url.get_mut(url) {
                entries.push((key_scope, diags.as_slice()));
            }
        }

        let mut batch = Vec::with_capacity(by_url.len());
        for (url, mut entries) in by_url {
            entries.sort_unstable_by_key(|(key_scope, _)| *key_scope);
            let merged = entries
                .into_iter()
                .flat_map(|(_, diags)| diags.iter().cloned())
                .collect();
            batch.push((url, merged));
        }

        // Send while holding the state lock so channel ordering matches the
        // linearization order of `sync` calls.
        let _ = state.tx.send(WorkerMessage::Publish(batch));
    }

    #[cfg(test)]
    async fn flush(&self) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            let state = self.state.lock().expect("DiagManager poisoned");
            let _ = state.tx.send(WorkerMessage::Flush(tx));
        }
        let _ = rx.await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::Notify;

    use super::*;

    fn diag(msg: &str) -> Diagnostic {
        Diagnostic {
            message: msg.to_string(),
            ..Default::default()
        }
    }

    fn test_url(name: &str) -> Url {
        Url::parse(&format!("file:///workspace/{name}")).unwrap()
    }

    type PublishedMap = Arc<Mutex<HashMap<Url, Vec<Diagnostic>>>>;

    fn recording_manager() -> (DiagManager, PublishedMap) {
        let published: PublishedMap = Arc::new(Mutex::new(HashMap::new()));
        let sink = Arc::clone(&published);
        let manager = DiagManager::with_publisher(Arc::new(move |url, diags| {
            let sink = Arc::clone(&sink);
            Box::pin(async move {
                sink.lock().unwrap().insert(url, diags);
            })
        }));
        (manager, published)
    }

    fn published_messages(published: &PublishedMap, url: &Url) -> Vec<String> {
        published
            .lock()
            .unwrap()
            .get(url)
            .unwrap()
            .iter()
            .map(|d| d.message.clone())
            .collect()
    }

    #[tokio::test]
    async fn sqf_sync_does_not_erase_config_diagnostics_on_shared_hpp() {
        let (dm, published) = recording_manager();
        let hpp = test_url("addons/a/script_component.hpp");

        dm.set_current(
            "config:/addons/a/config.cpp".to_string(),
            &hpp,
            vec![diag("config error")],
        );
        dm.sync("config");
        dm.flush().await;
        assert_eq!(published_messages(&published, &hpp), vec!["config error"]);

        // Adding SQF diagnostics on the same .hpp merges with config diagnostics
        dm.set_current(
            "sqf:/addons/a/fn_foo.sqf".to_string(),
            &hpp,
            vec![diag("sqf warning")],
        );
        dm.sync("sqf");
        dm.flush().await;
        assert_eq!(
            published_messages(&published, &hpp),
            vec!["config error", "sqf warning"]
        );

        // Clearing SQF diagnostics preserves config diagnostics on the same .hpp
        dm.clear_current("sqf:/addons/a/fn_foo.sqf");
        dm.sync("sqf");
        dm.flush().await;
        assert_eq!(published_messages(&published, &hpp), vec!["config error"]);

        // Clearing config diagnostics finally clears the file
        dm.clear_current("config:/addons/a/config.cpp");
        dm.sync("config");
        dm.flush().await;
        assert_eq!(published_messages(&published, &hpp), Vec::<String>::new());
    }

    #[tokio::test]
    async fn serialized_publish_prevents_stale_overwrite() {
        let log = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
        let first_started = Arc::new(Notify::new());
        let release_first = Arc::new(Notify::new());
        let calls = Arc::new(AtomicUsize::new(0));

        let log_c = Arc::clone(&log);
        let first_started_c = Arc::clone(&first_started);
        let release_first_c = Arc::clone(&release_first);
        let calls_c = Arc::clone(&calls);

        let dm = DiagManager::with_publisher(Arc::new(move |_url, diags| {
            let log_c = Arc::clone(&log_c);
            let first_started_c = Arc::clone(&first_started_c);
            let release_first_c = Arc::clone(&release_first_c);
            let call_num = calls_c.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if call_num == 0 {
                    first_started_c.notify_one();
                    release_first_c.notified().await;
                }
                log_c
                    .lock()
                    .unwrap()
                    .push(diags.into_iter().map(|d| d.message).collect());
            })
        }));

        let sqf = test_url("addons/a/fn_test.sqf");
        dm.set_current(
            "sqf:/addons/a/fn_test.sqf".to_string(),
            &sqf,
            vec![diag("stale")],
        );
        dm.sync("sqf");

        // Wait until the worker is mid-publish for the first batch
        first_started.notified().await;

        // Queue a newer state while the first publish is still in flight
        dm.set_current(
            "sqf:/addons/a/fn_test.sqf".to_string(),
            &sqf,
            vec![diag("fresh")],
        );
        dm.sync("sqf");

        release_first.notify_one();
        dm.flush().await;

        let history = log.lock().unwrap().clone();
        assert_eq!(
            history,
            vec![vec!["stale".to_string()], vec!["fresh".to_string()]]
        );
    }

    #[tokio::test]
    async fn concurrent_access_has_no_races() {
        let (dm, published) = recording_manager();
        let shared = test_url("addons/a/shared.hpp");

        let mut handles = Vec::new();
        for i in 0..16 {
            let dm = dm.clone();
            let url = shared.clone();
            handles.push(tokio::spawn(async move {
                let scope = if i % 2 == 0 {
                    format!("sqf:/addons/a/f{i}.sqf")
                } else {
                    format!("config:/addons/a/c{i}.cpp")
                };
                dm.set_current(scope.clone(), &url, vec![diag(&format!("msg-{i}"))]);
                let _ = dm.current(&scope, &url);
                dm.sync(if i % 2 == 0 { "sqf" } else { "config" });
                dm.clear_current(&scope);
                dm.sync(if i % 2 == 0 { "sqf" } else { "config" });
            }));
        }
        for handle in handles {
            handle.await.unwrap();
        }

        // Final deterministic state
        dm.set_current(
            "sqf:/final.sqf".to_string(),
            &shared,
            vec![diag("final-sqf")],
        );
        dm.set_current(
            "config:/final.cpp".to_string(),
            &shared,
            vec![diag("final-config")],
        );
        dm.sync("sqf");
        dm.sync("config");
        dm.flush().await;

        assert_eq!(
            published_messages(&published, &shared),
            vec!["final-config", "final-sqf"]
        );
    }
}
