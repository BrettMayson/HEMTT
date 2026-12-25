use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic, Label, Token};

use crate::{defines::{DefineSource, Defines}, Error};

/// Tried to use `#if` on a [`Unit`](crate::context::Definition::Unit) or [`FunctionDefinition`](crate::context::Definition::Function)
pub struct IfUnitOrFunction {
    /// The [`Token`] that was found
    token: Box<Token>,
    /// Similar defines
    similar: Vec<String>,
    /// The [`Token`] that was defined, `None` if it is from the command line, and if it is a unit
    defined: (Option<Token>, bool),
}

impl Code for IfUnitOrFunction {
    fn ident(&self) -> &'static str {
        "PE7"
    }

    fn token(&self) -> Option<&Token> {
        Some(&self.token)
    }

    fn message(&self) -> String {
        "attempted to use `#if` on a unit or function macro".to_string()
    }

    fn label_message(&self) -> String {
        format!(
            "attempted to use `#if` on {} macro `{}`",
            if self.defined.1 { "unit" } else { "function" },
            self.token.symbol().to_string().replace('\n', "\\n")
        )
    }

    fn help(&self) -> Option<String> {
        if self.similar.is_empty() {
            Some("did you mean to use `#ifdef`?".to_string())
        } else {
            Some(format!(
                "did you mean to use `{}`?",
                self.similar
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("`, `")
            ))
        }
    }

    fn can_replace(&self) -> bool {
        false
    }

    fn suggestion(&self) -> Option<String> {
        if self.similar.is_empty() {
            Some(format!("#ifdef {}", self.token.symbol()))
        } else {
            None
        }
    }

    fn note(&self) -> Option<String> {
        self.defined
            .0
            .is_none()
            .then(|| "defined as a unit on the command line".to_string())
    }

    fn expand_diagnostic(&self, diag: Diagnostic) -> Diagnostic {
        let Some(defined) = &self.defined.0 else {
            return diag;
        };
        diag.with_label(
            Label::secondary(
                defined.position().path().clone(),
                defined.position().span(),
            )
            .with_message(format!(
                "defined as a {} here",
                if self.defined.1 { "unit" } else { "function" }
            )),
        )
    }
}

impl IfUnitOrFunction {
    #[must_use]
    /// Create a new instance of `IfUnitOrFunction`
    /// 
    /// # Panics
    /// Panics if the token does not define anything in the defines
    pub fn new(token: Box<Token>, defines: &Defines) -> Self {
        Self {
            similar: defines
                .similar_values(token.symbol().to_string().trim())
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
            defined: {
                let (t, d, source) = defines
                    .get_readonly(token.symbol().to_string().trim())
                    .expect("define should exist on error about its type");
                (
                    (source != DefineSource::CommandLine).then(|| t.as_ref().clone()),
                    d.is_unit(),
                )
            },
            token,
        }
    }

    #[must_use]
    pub fn code(token: Token, defines: &Defines) -> Error {
        Error::Code(Arc::new(Self::new(Box::new(token), defines)))
    }
}
