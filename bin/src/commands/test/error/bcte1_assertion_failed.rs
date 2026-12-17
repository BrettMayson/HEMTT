use std::sync::Arc;

use hemtt_common::arma::control::fromarma::Failure;
use hemtt_workspace::reporting::{Code, Diagnostic, Label};

use crate::commands::test::locate::Location;

/// An assertion failed in a test
pub struct AssertionFailed {
    test: String,
    failure: Failure,
    /// Where the assertion was called, then its callers
    frames: Vec<Location>,
    /// Where the test was registered, used when the stack has no project frames
    fallback: Option<Location>,
}

impl Code for AssertionFailed {
    fn ident(&self) -> &'static str {
        "BCTE1"
    }

    fn link(&self) -> Option<&str> {
        Some("/commands/test.html")
    }

    fn message(&self) -> String {
        format!("test `{}` failed: {}", self.test, self.summary())
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        let mut diag = Diagnostic::from_code(self);
        let label = self.short();
        if let Some((first, callers)) = self.frames.split_first() {
            diag = diag.with_label(
                Label::primary(first.path.clone(), first.span.clone()).with_message(label),
            );
            for caller in callers {
                diag = diag.with_label(
                    Label::secondary(caller.path.clone(), caller.span.clone())
                        .with_message("called from here"),
                );
            }
        } else {
            diag = super::with_location(diag, self.fallback.as_ref(), "in this test");
            if self.failure.stack.is_empty() {
                diag = diag.with_note(format!(
                    "{label}\nArma did not provide a call stack, the location of the assertion is unknown"
                ));
            } else if let Some(frame) = self.failure.stack.iter().find(|f| !f.file.is_empty()) {
                diag = diag.with_note(format!("{label}\nat {}:{}", frame.file, frame.line));
            }
        }
        match (&self.failure.left, &self.failure.right) {
            (Some(left), Some(right)) => {
                diag = diag.with_note(format!(" left: {left}\nright: {right}"));
            }
            (Some(value), None) if self.failure.kind == "assert" => {
                diag = diag.with_note(format!("condition was `{value}`"));
            }
            _ => {}
        }
        Some(diag)
    }
}

impl AssertionFailed {
    #[must_use]
    pub fn code(
        test: String,
        failure: Failure,
        frames: Vec<Location>,
        fallback: Option<Location>,
    ) -> Arc<dyn Code> {
        Arc::new(Self {
            test,
            failure,
            frames,
            fallback,
        })
    }

    fn summary(&self) -> String {
        let summary = match self.failure.kind.as_str() {
            "assert" => "assertion failed",
            "assertEq" => "assertion `left == right` failed",
            "assertNotEq" => "assertion `left != right` failed",
            "fail" => "explicit failure",
            other => other,
        };
        if self.failure.message.is_empty() {
            summary.to_string()
        } else {
            format!("{summary}: {}", self.failure.message)
        }
    }

    fn short(&self) -> String {
        match (&self.failure.left, &self.failure.right) {
            (Some(left), Some(right)) => format!("left: {left}, right: {right}"),
            (Some(value), None) if self.failure.kind == "assert" => {
                format!("condition was `{value}`")
            }
            _ => "failed here".to_string(),
        }
    }
}
