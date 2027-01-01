use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic};

use crate::commands::launch::placeholders::PROJECT_ROOT;

pub struct UnknownPlaceholder {
    placeholder: String,
    parameter: String,
}

impl Code for UnknownPlaceholder {
    fn ident(&self) -> &'static str {
        "BCLE13"
    }

    fn link(&self) -> Option<&str> {
        Some("/commands/launch.html#parameters")
    }

    fn message(&self) -> String {
        format!("Unknown placeholder `{}`.", self.placeholder)
    }

    fn note(&self) -> Option<String> {
        Some(format!("in the launch parameter `{}`", self.parameter))
    }

    fn help(&self) -> Option<String> {
        Some(format!("the supported placeholder is `{PROJECT_ROOT}`"))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

impl UnknownPlaceholder {
    #[must_use]
    pub fn code(placeholder: String, parameter: String) -> Arc<dyn Code> {
        Arc::new(Self {
            placeholder,
            parameter,
        })
    }
}
