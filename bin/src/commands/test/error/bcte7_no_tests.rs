use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic, Severity};

/// No test files were found, or no tests matched the filters
pub struct NoTests {
    filtered: bool,
}

impl Code for NoTests {
    fn ident(&self) -> &'static str {
        "BCTE7"
    }

    fn link(&self) -> Option<&str> {
        Some("/commands/test.html")
    }

    fn severity(&self) -> Severity {
        Severity::Warning
    }

    fn message(&self) -> String {
        if self.filtered {
            String::from("no tests matched the filters")
        } else {
            String::from("no test files found")
        }
    }

    fn help(&self) -> Option<String> {
        if self.filtered {
            None
        } else {
            Some(String::from(
                "tests are `.sqf` files in an addon's `tests` folder, such as `addons/main/tests/math.sqf`",
            ))
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

impl NoTests {
    #[must_use]
    pub fn code(filtered: bool) -> Arc<dyn Code> {
        Arc::new(Self { filtered })
    }
}
