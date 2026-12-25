//! Whether the Arma HEMTT launched is still running
//!
//! On Windows HEMTT launches Arma itself, and can wait on the process. Elsewhere Arma is
//! launched through Steam, the child process is Steam's, which hands the launch to the
//! running Steam client and exits. Arma is found instead by its command line, which
//! includes the profile folder HEMTT created for it.

use std::{
    process::Child,
    time::{Duration, Instant},
};

/// How often the process list is read, it is not free
const POLL: Duration = Duration::from_secs(1);
/// How long Arma must be gone for before it has exited
///
/// Proton starts Arma through a chain of processes, there can be a moment between them
const GONE_FOR: Duration = Duration::from_secs(15);

pub struct ArmaProcess {
    child: Child,
    /// Lowercase text only Arma's command line, or the wrappers running it, contain
    marker: String,
    /// When Arma was last seen running
    last_seen: Option<Instant>,
    last_poll: Option<Instant>,
}

impl ArmaProcess {
    pub fn new(child: Child, profile: &str) -> Self {
        Self {
            child,
            marker: format!("-profiles={profile}").to_lowercase(),
            last_seen: None,
            last_poll: None,
        }
    }

    /// Whether Arma has been seen running, always `true` on Windows
    pub const fn seen(&self) -> bool {
        cfg!(windows) || self.last_seen.is_some()
    }

    /// Whether the launched Arma has exited
    ///
    /// Arma is only known to have exited once it has been seen running
    pub fn exited(&mut self) -> bool {
        if cfg!(windows) {
            return match self.child.try_wait() {
                Ok(Some(_)) => true,
                Ok(None) => false,
                Err(e) => {
                    warn!("No longer able to determine Arma's status: {e}");
                    true
                }
            };
        }
        if self.last_poll.is_some_and(|last| last.elapsed() < POLL) {
            return false;
        }
        self.last_poll = Some(Instant::now());
        if !find(&self.marker).is_empty() {
            if self.last_seen.is_none() {
                debug!("Arma is running");
            }
            self.last_seen = Some(Instant::now());
        }
        self.last_seen.is_some_and(|seen| seen.elapsed() > GONE_FOR)
    }
}

impl ArmaProcess {
    /// Close Arma, when it can not be relied on to close itself
    pub fn kill(&mut self) {
        if cfg!(windows) {
            if let Err(e) = self.child.kill() {
                warn!("Unable to close Arma: {e}");
            }
            return;
        }
        for pid in find(&self.marker) {
            debug!("Closing Arma process {pid}");
            if let Err(e) = std::process::Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status()
            {
                warn!("Unable to close Arma: {e}");
            }
        }
    }
}

/// The processes with the marker in their command line
fn find(marker: &str) -> Vec<u32> {
    let Ok(entries) = fs_err::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_string_lossy().parse::<u32>().ok()?;
            let cmdline = fs_err::read(entry.path().join("cmdline")).ok()?;
            command_line_matches(&String::from_utf8_lossy(&cmdline), marker).then_some(pid)
        })
        .collect()
}

/// Whether a `/proc/*/cmdline`, arguments separated by nul, is Arma with the marker
///
/// One of the arguments must be an Arma executable, HEMTT's own command to Steam
/// has the marker but no executable, and exits as soon as Steam has the launch
fn command_line_matches(cmdline: &str, marker: &str) -> bool {
    let cmdline = cmdline.to_lowercase();
    let is_arma = cmdline.split('\0').any(|arg| {
        let file = arg.rsplit(['/', '\\']).next().unwrap_or(arg);
        file.starts_with("arma3")
            && std::path::Path::new(file)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    });
    is_arma && cmdline.contains(marker)
}

#[cfg(test)]
mod tests {
    use super::command_line_matches;

    const MARKER: &str = "-profiles=z:\\tmp\\hemtt\\brett\\profile";

    #[test]
    fn matches_arma_under_proton() {
        assert!(command_line_matches(
            "S:\\steamapps\\common\\Arma 3\\Arma3_x64.exe\0-profiles=Z:\\tmp\\hemtt\\brett\\profile\0-name=hemtt\0",
            MARKER
        ));
        assert!(command_line_matches(
            "/usr/bin/python3\0/steam/proton\0waitforexitandrun\0/steamapps/common/Arma 3/arma3launcher.exe\0-profiles=Z:\\tmp\\hemtt\\brett\\profile\0",
            MARKER
        ));
    }

    #[test]
    fn ignores_other_processes() {
        // HEMTT's own command line, and Arma started by someone else
        assert!(!command_line_matches("hemtt\0test\0", MARKER));
        assert!(!command_line_matches(
            "S:\\steamapps\\common\\Arma 3\\Arma3_x64.exe\0-profiles=C:\\Users\\me\0",
            MARKER
        ));
        assert!(!command_line_matches(
            "cat\0/tmp/hemtt/brett/profile\0",
            MARKER
        ));
        // HEMTT's command to Steam, it exits once Steam has it
        assert!(!command_line_matches(
            "distrobox-host-exec\0steam\0-applaunch\x00107410\0-profiles=Z:\\tmp\\hemtt\\brett\\profile\0-cfg=\"Z:\\tmp\\hemtt\\brett\\profile\\arma3.cfg\"\0",
            MARKER
        ));
    }
}
