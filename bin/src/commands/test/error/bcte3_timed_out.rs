use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic};

use crate::commands::test::locate::Location;

/// A test did not finish within its timeout
pub struct TimedOut {
    test: String,
    seconds: f64,
    location: Option<Location>,
}

impl Code for TimedOut {
    fn ident(&self) -> &'static str {
        "BCTE3"
    }

    fn link(&self) -> Option<&str> {
        Some("/commands/test.html")
    }

    fn message(&self) -> String {
        format!(
            "test `{}` timed out after {} seconds",
            self.test, self.seconds
        )
    }

    fn help(&self) -> Option<String> {
        Some(String::from(
            "pass a timeout in seconds as the third argument to `hemtt_fnc_test`, or use `hemtt test --timeout`",
        ))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(super::with_location(
            Diagnostic::from_code(self),
            self.location.as_ref(),
            "did not finish",
        ))
    }
}

impl TimedOut {
    #[must_use]
    pub fn code(test: String, seconds: f64, location: Option<Location>) -> Arc<dyn Code> {
        Arc::new(Self {
            test,
            seconds,
            location,
        })
    }
}
