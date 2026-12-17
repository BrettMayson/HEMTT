use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic};

pub struct BinarizeCrashed {
    file: String,
    code: i32,
}
impl Code for BinarizeCrashed {
    fn ident(&self) -> &'static str {
        "BBE10"
    }

    fn message(&self) -> String {
        format!(
            "Binarize crashed with code {} while on {}.",
            self.code, self.file
        )
    }

    fn note(&self) -> Option<String> {
        Some("Binarize is part of Arma 3 Tools, not HEMTT. It was run twice.".to_string())
    }

    fn help(&self) -> Option<String> {
        Some("If it keeps crashing on this file, check that Object Builder can open it".to_string())
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

impl BinarizeCrashed {
    pub fn code(file: String, code: i32) -> Arc<dyn Code> {
        Arc::new(Self { file, code })
    }
}
