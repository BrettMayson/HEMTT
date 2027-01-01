use std::{path::PathBuf, sync::atomic::AtomicBool};

static GLOBAL_LOCK: AtomicBool = AtomicBool::new(false);

/// A temporary directory that is deleted when dropped.
///
/// Only one `TemporaryDirectory` can exist at a time, to avoid
/// issues with changing the current working directory.
///
/// Subsequent attempts to create a `TemporaryDirectory` while one
/// already exists will block until the existing one is dropped.
///
/// The current working directory is changed to the temporary directory, and
/// restored when the `TemporaryDirectory` is dropped.
///
/// `HEMTT_ARMA3_PATH` is pointed at an empty `arma3` folder inside the temporary
/// directory, so commands like `hemtt dev` never create links in a real Arma 3
/// installation, and `HEMTT_CONFIG_DIR` at an empty `config` folder, so the
/// global configuration of whoever runs the tests isn't used.
#[derive(Debug)]
pub struct TemporaryDirectory {
    path: PathBuf,
    original: PathBuf,
    original_arma3: Option<std::ffi::OsString>,
    original_config: Option<std::ffi::OsString>,
}

/// Overrides where HEMTT looks for Arma 3, matches `hemtt_common::steam::ARMA3_PATH_VAR`
pub const ARMA3_PATH_VAR: &str = "HEMTT_ARMA3_PATH";

/// Overrides the folder of HEMTT's global configuration, matches
/// `hemtt_common::config::CONFIG_DIR_VAR`
pub const CONFIG_DIR_VAR: &str = "HEMTT_CONFIG_DIR";

impl TemporaryDirectory {
    #[must_use]
    /// Create a new `TemporaryDirectory`.
    ///
    /// # Panics
    /// - Panics if the directory cannot be created.
    /// - Panics if the current directory cannot be changed.
    /// - Panics if the global lock cannot be acquired within 5 minutes.
    pub fn new() -> Self {
        let start = std::time::Instant::now();
        loop {
            if GLOBAL_LOCK
                .compare_exchange(
                    false,
                    true,
                    std::sync::atomic::Ordering::SeqCst,
                    std::sync::atomic::Ordering::SeqCst,
                )
                .is_ok()
            {
                break;
            }
            assert!(
                (start.elapsed().as_secs() <= 300),
                "Could not acquire global lock for temporary directory"
            );
            std::thread::yield_now();
        }
        let random_id = rand::random::<u64>();
        let path = std::env::temp_dir().join(format!("hemtt_test_{random_id}"));
        fs_err::create_dir(&path).expect("Failed to create temporary directory");
        let original = std::env::current_dir().expect("Failed to get current directory");
        std::env::set_current_dir(&path).expect("Failed to set current directory");
        let arma3 = path.join("arma3");
        fs_err::create_dir(&arma3).expect("Failed to create the Arma 3 sandbox");
        let original_arma3 = std::env::var_os(ARMA3_PATH_VAR);
        // SAFETY: the global lock means only one `TemporaryDirectory` changes it at a time
        unsafe { std::env::set_var(ARMA3_PATH_VAR, &arma3) };
        let config = path.join("config");
        fs_err::create_dir(&config).expect("Failed to create the global config sandbox");
        let original_config = std::env::var_os(CONFIG_DIR_VAR);
        // SAFETY: as above
        unsafe { std::env::set_var(CONFIG_DIR_VAR, &config) };
        Self {
            path,
            original,
            original_arma3,
            original_config,
        }
    }

    #[must_use]
    /// Create a `TemporaryDirectory` by copying the contents of an existing directory.
    ///
    /// # Panics
    /// - Panics if the directory cannot be copied.
    /// - Panics if the current directory cannot be changed.
    /// - Panics if the global lock cannot be acquired within 5 minutes.
    pub fn copy(from: &std::path::Path) -> Self {
        let temp_dir = Self::new();
        fs_extra::dir::copy(
            from,
            &temp_dir.path,
            &fs_extra::dir::CopyOptions {
                content_only: true,
                ..Default::default()
            },
        )
        .unwrap_or_else(|_| {
            println!("from exists: {}", from.exists());
            println!("to exists: {}", temp_dir.path.exists());
            panic!(
                "Failed to copy directory from {} to {}",
                from.display(),
                temp_dir.path.display()
            )
        });
        std::env::set_current_dir(&temp_dir.path).expect("Failed to set current directory");
        temp_dir
    }
}

impl Default for TemporaryDirectory {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        std::env::set_current_dir(&self.original).expect("Failed to set current directory");
        // SAFETY: still holding the global lock
        unsafe {
            for (var, original) in [
                (ARMA3_PATH_VAR, &self.original_arma3),
                (CONFIG_DIR_VAR, &self.original_config),
            ] {
                match original {
                    Some(value) => std::env::set_var(var, value),
                    None => std::env::remove_var(var),
                }
            }
        }
        fs_err::remove_dir_all(&self.path).expect("Failed to remove temporary directory");
        GLOBAL_LOCK.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

impl AsRef<std::path::Path> for TemporaryDirectory {
    fn as_ref(&self) -> &std::path::Path {
        &self.path
    }
}

impl std::ops::Deref for TemporaryDirectory {
    type Target = std::path::Path;

    fn deref(&self) -> &Self::Target {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::TemporaryDirectory;

    #[test]
    fn creation() {
        let temp_dir = TemporaryDirectory::new();
        assert!(temp_dir.as_ref().exists());
    }

    #[test]
    fn deletion() {
        let path_buf;
        {
            let temp_dir = TemporaryDirectory::new();
            path_buf = temp_dir.as_ref().to_path_buf();
            assert!(path_buf.exists());
        }
        assert!(!path_buf.exists());
    }

    #[test]
    fn lock() {
        let start = std::time::Instant::now();

        let handle1 = std::thread::spawn(move || {
            let _temp_dir = TemporaryDirectory::new();
            std::thread::sleep(std::time::Duration::from_millis(50));
        });
        let handle2 = std::thread::spawn(move || {
            let _temp_dir = TemporaryDirectory::new();
            std::thread::sleep(std::time::Duration::from_millis(50));
        });

        handle1.join().expect("Thread 1 panicked");
        handle2.join().expect("Thread 2 panicked");

        let elapsed = start.elapsed();
        // If threads ran serially (locked), total time should be ~100ms
        // If they ran in parallel (no lock), total time would be ~50ms
        assert!(
            elapsed.as_millis() >= 90,
            "Threads appear to have run in parallel ({}ms), lock may not be working",
            elapsed.as_millis()
        );
    }

    #[test]
    fn arma3_is_sandboxed() {
        let temp_dir = TemporaryDirectory::new();
        let arma3 = std::path::PathBuf::from(
            std::env::var_os(super::ARMA3_PATH_VAR).expect("variable is set"),
        );
        assert_eq!(arma3, temp_dir.join("arma3"));
        assert!(arma3.is_dir());
    }

    #[test]
    fn global_config_is_sandboxed() {
        let temp_dir = TemporaryDirectory::new();
        let config = std::path::PathBuf::from(
            std::env::var_os(super::CONFIG_DIR_VAR).expect("variable is set"),
        );
        assert_eq!(config, temp_dir.join("config"));
        assert!(config.is_dir());
        assert_eq!(fs_err::read_dir(&config).expect("readable").count(), 0);
    }

    #[test]
    fn change_directory() {
        let original = std::env::current_dir().expect("Failed to get current directory");
        {
            let temp_dir = TemporaryDirectory::new();
            let current = std::env::current_dir().expect("Failed to get current directory");
            // Canonicalize paths to handle symlinks (e.g., /var -> /private/var on macOS)
            let current_canonical =
                fs_err::canonicalize(&current).expect("Failed to canonicalize current directory");
            let temp_canonical = fs_err::canonicalize(temp_dir.as_ref())
                .expect("Failed to canonicalize temp directory");
            assert_eq!(current_canonical, temp_canonical);
            assert_ne!(current, original);
        }
        let current = std::env::current_dir().expect("Failed to get current directory");
        assert_eq!(current, original);
    }
}
