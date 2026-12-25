use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic};

/// The summary of a test run with failures, reported last
pub struct TestsFailed {
    failed: Vec<String>,
    passed: usize,
}

impl Code for TestsFailed {
    fn ident(&self) -> &'static str {
        "BCTE6"
    }

    fn link(&self) -> Option<&str> {
        Some("/commands/test.html")
    }

    fn message(&self) -> String {
        format!(
            "test result: FAILED. {} passed; {} failed",
            self.passed,
            self.failed.len()
        )
    }

    fn note(&self) -> Option<String> {
        Some(format!("failures:\n    {}", self.failed.join("\n    ")))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

impl TestsFailed {
    #[must_use]
    pub fn code(failed: Vec<String>, passed: usize) -> Arc<dyn Code> {
        Arc::new(Self { failed, passed })
    }
}
