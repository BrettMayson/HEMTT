use std::{fmt::Write, sync::Arc};

use hemtt_common::arma::control::fromarma::ScriptError;
use hemtt_workspace::reporting::{Code, Diagnostic};

use crate::commands::test::locate::Location;

/// A script error occurred while a test was running
pub struct TestScriptError {
    test: String,
    error: ScriptError,
    /// How many times the error occurred during the test
    count: usize,
    location: Option<Location>,
    /// Where the test was registered, used when the error is outside the project
    fallback: Option<Location>,
}

impl Code for TestScriptError {
    fn ident(&self) -> &'static str {
        "BCTE2"
    }

    fn link(&self) -> Option<&str> {
        Some("/commands/test.html")
    }

    fn message(&self) -> String {
        format!(
            "test `{}` failed: script error: {}",
            self.test,
            arma_error(&self.error.message)
        )
    }

    fn note(&self) -> Option<String> {
        (self.count > 1).then(|| format!("occurred {} times", self.count))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        let diag = Diagnostic::from_code(self);
        if self.location.is_some() {
            return Some(super::with_location(
                diag,
                self.location.as_ref(),
                &arma_error(&self.error.message),
            ));
        }
        let mut diag = super::with_location(diag, self.fallback.as_ref(), "in this test");
        if !self.error.file.is_empty() {
            let mut note = format!("at {}:{}", self.error.file, self.error.line);
            if !self.error.snippet.is_empty() {
                let _ = write!(note, "\n{}", self.error.snippet);
            }
            diag = diag.with_note(note);
        }
        Some(diag)
    }
}

impl TestScriptError {
    #[must_use]
    pub fn code(
        test: String,
        error: ScriptError,
        count: usize,
        location: Option<Location>,
        fallback: Option<Location>,
    ) -> Arc<dyn Code> {
        Arc::new(Self {
            test,
            error,
            count,
            location,
            fallback,
        })
    }
}

/// Arma's error text, without its `Error ` prefix, starting lowercase
fn arma_error(message: &str) -> String {
    let message = message.trim();
    let message = message.strip_prefix("Error ").unwrap_or(message).trim();
    let mut chars = message.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn arma_error() {
        assert_eq!(
            super::arma_error("Error Undefined variable in expression: _x"),
            "undefined variable in expression: _x"
        );
        assert_eq!(
            super::arma_error(" Type Array, expected Number "),
            "type Array, expected Number"
        );
        assert_eq!(super::arma_error(""), "");
    }
}
