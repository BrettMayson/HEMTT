use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic};

/// Arma closed before every test had run
pub struct ArmaClosed {
    running: Option<String>,
    not_run: usize,
}

impl Code for ArmaClosed {
    fn ident(&self) -> &'static str {
        "BCTE5"
    }

    fn link(&self) -> Option<&str> {
        Some("/commands/test.html")
    }

    fn message(&self) -> String {
        String::from("Arma closed before the tests finished")
    }

    fn note(&self) -> Option<String> {
        let mut notes = Vec::new();
        if let Some(running) = &self.running {
            notes.push(format!("`{running}` was running"));
        }
        if self.not_run > 0 {
            notes.push(format!(
                "{} test{} did not run",
                self.not_run,
                if self.not_run == 1 { "" } else { "s" }
            ));
        }
        if notes.is_empty() {
            None
        } else {
            Some(notes.join("\n"))
        }
    }

    fn help(&self) -> Option<String> {
        Some(String::from(
            "check the Arma RPT log in the hemtt profile, run with `-v` to see messages from Arma",
        ))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

impl ArmaClosed {
    #[must_use]
    pub fn code(running: Option<String>, not_run: usize) -> Arc<dyn Code> {
        Arc::new(Self { running, not_run })
    }
}
