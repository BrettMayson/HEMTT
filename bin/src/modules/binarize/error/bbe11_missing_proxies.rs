use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic, Severity};

pub struct MissingProxies {
    p3d: String,
    proxies: Vec<String>,
}
impl Code for MissingProxies {
    fn ident(&self) -> &'static str {
        "BBE11"
    }

    fn severity(&self) -> Severity {
        Severity::Warning
    }

    fn message(&self) -> String {
        format!(
            "{} has {} {} that {} not exist:\n  {}",
            self.p3d,
            self.proxies.len(),
            if self.proxies.len() == 1 {
                "proxy"
            } else {
                "proxies"
            },
            if self.proxies.len() == 1 {
                "does"
            } else {
                "do"
            },
            self.proxies.join("\n  ")
        )
    }

    fn help(&self) -> Option<String> {
        if self.proxies.iter().any(|t| t.contains('/')) {
            Some("Forward slashes are not valid in paths".to_string())
        } else {
            None
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

impl MissingProxies {
    pub fn code(p3d: String, proxies: Vec<String>) -> Arc<dyn Code> {
        Arc::new(Self { p3d, proxies })
    }
}
