use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic};

/// Arma stopped responding, or never started, so the tests could not all run
pub struct ArmaUnresponsive {
    reason: String,
    not_run: usize,
    help: &'static str,
}

impl Code for ArmaUnresponsive {
    fn ident(&self) -> &'static str {
        "BCTE8"
    }

    fn link(&self) -> Option<&str> {
        Some("/commands/test.html")
    }

    fn message(&self) -> String {
        format!("tests stopped: {}", self.reason)
    }

    fn note(&self) -> Option<String> {
        (self.not_run > 0).then(|| {
            format!(
                "{} test{} did not run",
                self.not_run,
                if self.not_run == 1 { "" } else { "s" }
            )
        })
    }

    fn help(&self) -> Option<String> {
        Some(self.help.to_string())
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

impl ArmaUnresponsive {
    #[must_use]
    pub fn code(reason: String, not_run: usize) -> Arc<dyn Code> {
        Arc::new(Self {
            reason,
            not_run,
            help: "a test may have frozen Arma, or removed the test mission's event handlers, \
                   check the Arma RPT log in the hemtt profile, run with `-v` to see messages from Arma",
        })
    }

    #[must_use]
    pub fn not_connected() -> Arc<dyn Code> {
        Arc::new(Self {
            reason: String::from("Arma did not connect to HEMTT"),
            not_run: 0,
            help: "check that Arma started, Steam may be waiting for input or updating Arma, \
                   or Arma may have closed while loading mods, check its RPT log",
        })
    }
}
