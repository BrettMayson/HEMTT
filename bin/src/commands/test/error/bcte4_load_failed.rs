use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic};

use crate::commands::test::locate::Location;

/// A test file could not be loaded
pub struct LoadFailed {
    file: String,
    reason: String,
    location: Option<Location>,
}

impl Code for LoadFailed {
    fn ident(&self) -> &'static str {
        "BCTE4"
    }

    fn link(&self) -> Option<&str> {
        Some("/commands/test.html")
    }

    fn message(&self) -> String {
        format!("failed to load test file `{}`: {}", self.file, self.reason)
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(super::with_location(
            Diagnostic::from_code(self),
            self.location.as_ref(),
            &self.reason,
        ))
    }
}

impl LoadFailed {
    #[must_use]
    pub fn code(file: String, reason: String, location: Option<Location>) -> Arc<dyn Code> {
        Arc::new(Self {
            file,
            reason,
            location,
        })
    }
}
