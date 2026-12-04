//! Run work once a burst of events for the same document has settled, such
//! as checking a file once the user pauses typing rather than on every key.

use std::{
    future::Future,
    sync::{
        LazyLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use dashmap::DashMap;
use url::Url;

static NEXT: AtomicU64 = AtomicU64::new(0);
static PENDING: LazyLock<DashMap<Url, u64>> = LazyLock::new(DashMap::new);

/// Run `work` for `url` after `delay`, unless this is called again for the
/// same `url` before then, which replaces it.
pub fn after<F, Fut>(url: Url, delay: Duration, work: F)
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    PENDING.insert(url.clone(), id);
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        if PENDING
            .remove_if(&url, |_, pending| *pending == id)
            .is_some()
        {
            work().await;
        }
    });
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use url::Url;

    use super::after;

    #[tokio::test]
    async fn only_the_last_of_a_burst_runs() {
        let url = Url::parse("file:///debounce/a.sqf").expect("url");
        let runs = Arc::new(AtomicUsize::new(0));
        let last = Arc::new(AtomicUsize::new(0));
        for i in 1..=5 {
            let runs = runs.clone();
            let last = last.clone();
            after(url.clone(), Duration::from_millis(50), move || async move {
                runs.fetch_add(1, Ordering::SeqCst);
                last.store(i, Ordering::SeqCst);
            });
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(last.load(Ordering::SeqCst), 5);
    }
}
