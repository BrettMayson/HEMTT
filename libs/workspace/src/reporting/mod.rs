//! Reporting module

use std::fmt::Debug;

mod char_index;
mod definition;
pub mod diagnostic;
mod directives;
mod expansion_metadata_store;
mod files;
mod fix;
mod macro_expander;
mod macros;
mod output;
mod processed;
mod symbol;
mod token;
mod toml_lint;
mod whitespace;

pub use char_index::CharIndex;
pub use codespan_reporting::diagnostic::Severity;
pub use definition::{Definition, FunctionDefinition};
pub use diagnostic::{Diagnostic, Label};
pub use directives::{
    Branch, BranchEdge, BranchId, Conditional, Directives, Suppression, without_comments,
};
pub use expansion_metadata_store::ExpansionMetadataStore;
pub use files::{WorkspaceFile, WorkspaceFiles};
pub use fix::Fix;
pub use macro_expander::{ExpansionMetadata, MacroExpander};
pub use macros::{MacroExpansionContext, MacroFrame};
pub use output::Output;
pub use processed::{CacheProcessed, Mapping, Processed, Sources};
pub use symbol::Symbol;
pub use token::Token;
pub use toml_lint::TomlLintCode;
pub use whitespace::Whitespace;

pub type Codes = Vec<std::sync::Arc<dyn Code>>;

pub trait CodesExt {
    fn failed(&self) -> bool;
}

impl CodesExt for Codes {
    fn failed(&self) -> bool {
        self.iter().any(|c| c.severity() == Severity::Error)
    }
}

/// A coded error or warning
pub trait Code: Send + Sync {
    /// The token of the code
    fn token(&self) -> Option<&Token> {
        None
    }
    /// Was the code from an include
    fn include(&self) -> bool {
        false
    }
    /// The code identifier
    fn ident(&self) -> &'static str;
    fn link(&self) -> Option<&str> {
        None
    }
    /// Message explaining the error
    fn message(&self) -> String;
    /// Message explaining the error, applied to the label
    fn label_message(&self) -> String {
        self.message()
    }
    /// Severity of the error
    fn severity(&self) -> Severity {
        Severity::Error
    }
    /// Help message, if any
    fn help(&self) -> Option<String> {
        None
    }
    /// Note, if any
    fn note(&self) -> Option<String> {
        None
    }
    /// Code suggestion, if any
    fn suggestion(&self) -> Option<String> {
        None
    }
    /// If the suggestion can replace the code that is labelled, and is not only an example
    fn can_replace(&self) -> bool {
        true
    }

    /// A diagnostic for the LSP / terminal
    fn diagnostic(&self) -> Option<Diagnostic> {
        let mut diag = Diagnostic::new(self.ident(), self.message()).set_severity(self.severity());
        if let Some(token) = self.token() {
            diag = diag.with_label(
                Label::primary(token.position().path().clone(), token.position().span())
                    .with_message(self.label_message()),
            );
        }
        if let Some(note) = self.note() {
            diag = diag.with_note(note);
        }
        if let Some(help) = self.help() {
            diag = diag.with_help(help);
        }
        if let Some(suggestion) = self.suggestion() {
            diag = diag.with_suggestion(suggestion);
        }
        diag.can_replace = self.can_replace();
        diag = self.expand_diagnostic(diag);
        Some(diag)
    }

    /// Expand the default diagnostic with additional information
    fn expand_diagnostic(&self, diag: Diagnostic) -> Diagnostic {
        diag
    }
}

impl Debug for dyn Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.ident())
    }
}

#[must_use]
/// Get the original span and file for a given span in the processed source
pub fn get_span_info(
    span: &std::ops::Range<usize>,
    processed: &Processed,
) -> Option<(crate::WorkspacePath, std::ops::Range<usize>)> {
    let map_start = processed.mapping(span.start)?;
    let map_end = processed.mapping(span.end)?;
    let map_file = processed.source(map_start.source())?;
    Some((
        map_file.0.clone(),
        map_start.original_start()..map_end.original_start(),
    ))
}
