use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic};

pub struct TerminalNotInput {
    missing: Vec<&'static str>,
}

impl Code for TerminalNotInput {
    fn ident(&self) -> &'static str {
        "BCNE1"
    }

    fn message(&self) -> String {
        "There is no interactive terminal to ask for the details of the project.".to_string()
    }

    fn help(&self) -> Option<String> {
        Some(format!("Add {}", self.missing.join(", ")))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

impl TerminalNotInput {
    pub fn code(missing: Vec<&'static str>) -> Arc<dyn Code> {
        Arc::new(Self { missing })
    }
}
