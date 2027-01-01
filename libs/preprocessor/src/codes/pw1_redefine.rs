use hemtt_workspace::{
    WorkspacePath,
    reporting::{Code, Diagnostic, Label, Severity, Token},
};

#[allow(unused)]
/// Unexpected token
pub struct RedefineMacro {
    /// The [`Token`] that was defined
    token: Box<Token>,
    token_file_source: Vec<WorkspacePath>,
    /// The original [`Token`] that was defined and its files, `None` if it is from the command line
    original: Option<(Box<Token>, Vec<WorkspacePath>)>,
}

impl Code for RedefineMacro {
    fn ident(&self) -> &'static str {
        "PW1"
    }

    fn severity(&self) -> Severity {
        Severity::Warning
    }

    fn token(&self) -> Option<&Token> {
        Some(&self.token)
    }

    fn message(&self) -> String {
        "redefining macro".to_string()
    }

    fn label_message(&self) -> String {
        self.message()
    }

    fn help(&self) -> Option<String> {
        let Some((original, _)) = &self.original else {
            return Some("use `#ifndef` to keep the definition from the command line".to_string());
        };
        if self.token.position() == original.position() {
            return Some("a file is being included multiple times".to_string());
        }
        Some("`#undef` macros before redefining them".to_string())
    }

    fn note(&self) -> Option<String> {
        let Some((original, original_file_source)) = &self.original else {
            return Some("previously defined on the command line".to_string());
        };
        if self.token.position() != original.position() {
            return None;
        }
        let original = original_file_source
            .iter()
            .map(WorkspacePath::as_str)
            .collect::<Vec<_>>();
        let token = self
            .token_file_source
            .iter()
            .map(WorkspacePath::as_str)
            .collect::<Vec<_>>();
        let first_original = original.first().unwrap_or(&"");
        let last_original = original.last().unwrap_or(&"");
        let first_token = token.first().unwrap_or(&"");
        let last_token = token.last().unwrap_or(&"");
        let original = original
            .iter()
            .skip(1)
            .take(original.len() - 2)
            .collect::<Vec<_>>();
        let token = token
            .iter()
            .skip(1)
            .take(token.len() - 2)
            .collect::<Vec<_>>();
        let original = original
            .iter()
            .map(|s| format!("\n ├── {s}"))
            .collect::<Vec<_>>()
            .join("\n");
        let token = token
            .iter()
            .map(|s| format!("\n ├── {s}"))
            .collect::<Vec<_>>()
            .join("\n");
        Some(format!(
            "First from\n {first_original}{original}\n └── {last_original}\nSecond from\n {first_token}{token}\n └── {last_token}",
        ))
    }

    fn expand_diagnostic(&self, diag: Diagnostic) -> Diagnostic {
        let Some((original, _)) = &self.original else {
            return diag;
        };
        diag.with_label(
            Label::secondary(
                original.position().path().clone(),
                original.position().span().start..original.position().span().end,
            )
            .with_message("previous definition here"),
        )
    }
}

impl RedefineMacro {
    #[must_use]
    pub const fn new(
        token: Box<Token>,
        token_file_source: Vec<WorkspacePath>,
        original: Option<(Box<Token>, Vec<WorkspacePath>)>,
    ) -> Self {
        Self {
            token,
            token_file_source,
            original,
        }
    }
}
