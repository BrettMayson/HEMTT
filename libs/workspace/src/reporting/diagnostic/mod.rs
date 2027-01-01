pub use ansi_term::Colour::*;

use codespan_reporting::{
    diagnostic::{LabelStyle, Severity},
    files::Files,
    term::termcolor::Ansi,
};

use crate::WorkspacePath;

use self::annotation::Annotation;
pub use self::label::Label;

use super::{Code, Mapping, WorkspaceFiles};

mod annotation;
mod label;

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub link: Option<String>,
    pub message: String,
    pub labels: Vec<Label>,
    pub notes: Vec<String>,
    pub help: Vec<String>,
    pub suggestions: Vec<String>,
    /// Code that does nothing and can be removed, editors fade it out
    pub unnecessary: Vec<Label>,
    /// If the suggestion can replace the code that is labelled
    pub can_replace: bool,
}

impl Diagnostic {
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code: code.into(),
            link: None,
            message: message.into(),
            labels: Vec::new(),
            notes: Vec::new(),
            help: Vec::new(),
            suggestions: Vec::new(),
            unnecessary: Vec::new(),
            can_replace: true,
        }
    }

    pub fn from_code(code: &impl Code) -> Self {
        let mut diag = Self::new(code.ident(), code.message()).set_severity(code.severity());
        diag.can_replace = code.can_replace();
        diag.link = code.link().map(std::string::ToString::to_string);
        if let Some(note) = code.note() {
            diag.notes.push(note);
        }
        if let Some(help) = code.help() {
            diag.help.push(help);
        }
        if let Some(suggestion) = code.suggestion() {
            diag.suggestions.push(suggestion);
        }
        diag
    }

    pub fn from_code_processed_skip_macros(
        code: &impl Code,
        mut span: std::ops::Range<usize>,
        processed: &crate::reporting::Processed,
    ) -> Option<Self> {
        let mut diag = Self::new(code.ident(), code.message()).set_severity(code.severity());

        // Error out out bounds, will never show, just use last char
        if span.start >= processed.output_chars() {
            span.start = processed.output_chars().saturating_sub(1);
            span.end = span.start;
        }
        let map_start = processed.mapping_no_macros(span.start)?;
        let map_file = processed.source(map_start.source())?;
        diag.labels.push(
            Label::primary(
                map_file.0.clone(),
                map_start.original_start()..map_start.original_end(),
            )
            .with_message(code.label_message()),
        );
        // the label is what uses the macro, and the suggestion is for what is in it
        diag.can_replace = code.can_replace()
            && !processed
                .mapping(span.start)
                .is_some_and(Mapping::was_macro);
        diag.link = code.link().map(std::string::ToString::to_string);
        if let Some(note) = code.note() {
            diag.notes.push(note);
        }
        if let Some(help) = code.help() {
            diag.help.push(help);
        }
        if let Some(suggestion) = code.suggestion() {
            diag.suggestions.push(suggestion);
        }
        Some(diag)
    }

    pub fn from_code_processed(
        code: &impl Code,
        mut span: std::ops::Range<usize>,
        processed: &crate::reporting::Processed,
    ) -> Option<Self> {
        let mut diag = Self::new(code.ident(), code.message()).set_severity(code.severity());

        // Error out out bounds, will never show, just use last char
        if span.start >= processed.output_chars() {
            span.start = processed.output_chars().saturating_sub(1);
            span.end = span.start;
        }
        let map_start = processed.mapping(span.start)?;
        let map_end = processed.mapping(span.end)?;
        let map_file = processed.source(map_start.source())?;
        diag.labels.push(
            Label::primary(
                map_file.0.clone(),
                map_start.original_start()..map_end.original_start(),
            )
            .with_message(code.label_message()),
        );
        diag.can_replace = code.can_replace()
            && !is_cut_by_macro(
                map_start,
                map_end,
                processed.mapping(span.end.saturating_sub(1)),
            )
            && !processed.has_directive(
                &map_file.0,
                &(map_start.original_start()..map_end.original_start()),
            );
        diag.link = code.link().map(std::string::ToString::to_string);
        if let Some(note) = code.note() {
            diag.notes.push(note);
        }
        if let Some(help) = code.help() {
            diag.help.push(help);
        }
        if let Some(suggestion) = code.suggestion() {
            diag.suggestions.push(suggestion);
        }
        Some(diag)
    }

    #[must_use]
    pub const fn set_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    #[must_use]
    pub fn with_code(mut self, code: String) -> Self {
        self.code = code;
        self
    }

    #[must_use]
    pub fn set_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    #[must_use]
    pub fn clear_labels(mut self) -> Self {
        self.labels.clear();
        self
    }

    #[must_use]
    pub fn with_labels(mut self, labels: Vec<Label>) -> Self {
        self.labels.extend(labels);
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: Label) -> Self {
        self.labels.push(label);
        self
    }

    #[must_use]
    pub fn with_notes(mut self, notes: Vec<String>) -> Self {
        self.notes.extend(notes);
        self
    }

    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    #[must_use]
    pub fn with_helps(mut self, help: Vec<String>) -> Self {
        self.help.extend(help);
        self
    }

    #[must_use]
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help.push(help.into());
        self
    }

    #[must_use]
    pub fn with_suggestions(mut self, suggestions: Vec<String>) -> Self {
        self.suggestions.extend(suggestions);
        self
    }

    #[must_use]
    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestions.push(suggestion.into());
        self
    }

    /// Fade out code in editors, for code that does nothing and can be removed.
    /// When it is more than what is labelled, the rest is only faded and not underlined.
    #[must_use]
    pub fn with_unnecessary(mut self, label: Label) -> Self {
        self.unnecessary.push(label);
        self
    }

    /// Fade out what is labelled in editors, for code that does nothing and can be removed
    #[must_use]
    pub fn set_unnecessary(mut self) -> Self {
        self.unnecessary = self
            .labels
            .iter()
            .filter(|label| label.is_primary())
            .cloned()
            .collect();
        self
    }

    fn to_codespan(&self) -> codespan_reporting::diagnostic::Diagnostic<&WorkspacePath> {
        codespan_reporting::diagnostic::Diagnostic::new(self.severity)
            .with_code(
                if std::env::args().nth(0) == Some("hemtt".to_string())
                    && supports_hyperlinks::on(supports_hyperlinks::Stream::Stdout)
                {
                    self.link.as_ref().map_or_else(
                        || self.code.clone(),
                        |link| {
                            format!(
                                "{}",
                                terminal_link::Link::new(
                                    &self.code,
                                    &if link.starts_with("http") {
                                        link.clone()
                                    } else {
                                        format!("https://hemtt.dev{link}")
                                    }
                                )
                            )
                        },
                    )
                } else {
                    self.code.clone()
                },
            )
            .with_message(&self.message)
            .with_labels(self.labels.iter().map(|l| l.to_codespan()).collect())
            .with_notes({
                let mut notes = self
                    .notes
                    .iter()
                    .map(|n| format!("{}: {}", Cyan.paint("note"), n.replace('\n', "\n      ")))
                    .collect::<Vec<_>>();
                notes.extend(
                    self.help.iter().map(|h| {
                        format!("{}: {}", Yellow.paint("help"), h.replace('\n', "\n      "))
                    }),
                );
                notes.extend(
                    self.suggestions
                        .iter()
                        .map(|s| format!("{}: {}", Green.paint("try"), s.replace('\n', "\n     "))),
                );
                notes
            })
    }

    #[must_use]
    /// Convert the diagnostic to a string
    ///
    /// # Panics
    /// Will panic if the codespan term writer fails, or produces invalid utf8
    pub fn to_string(&self, files: &WorkspaceFiles) -> String {
        let diag = self.to_codespan();
        let config = codespan_reporting::term::Config::default();
        let mut buffer: Ansi<Vec<u8>> = Ansi::new(Vec::new());
        codespan_reporting::term::emit_to_write_style(&mut buffer, &config, files, &diag)
            .expect("emit should succeed");
        let ansi = String::from_utf8(buffer.into_inner())
            .expect("utf8")
            .replace("\u{1b}[34m", "\u{1b}[36m");
        if hemtt_common::ansi::ansi_supported() {
            ansi
        } else {
            String::from_utf8(strip_ansi_escapes::strip(ansi.as_bytes()))
                .expect("stripping ansi should succeed")
        }
    }

    #[must_use]
    /// Convert the diagnostic to an annotation for GitHub
    ///
    /// # Panics
    /// Will panic if the file is not found in the workspace
    pub fn to_annotations(&self, files: &WorkspaceFiles) -> Vec<Annotation> {
        self.labels
            .iter()
            .filter_map(|l| {
                if l.style == LabelStyle::Secondary {
                    return None;
                }
                l.message.as_ref()?;
                let start_line_index = files
                    .line_index(&l.file, l.span.start)
                    .expect("start line should be within file");
                let end_line_index = files
                    .line_index(&l.file, l.span.end)
                    .expect("end line should be within file");
                Some(Annotation {
                    path: l.file.data.path.as_str().to_string(),
                    start_line: files
                        .line_number(&l.file, start_line_index)
                        .expect("start line index should be within file"),
                    end_line: files
                        .line_number(&l.file, end_line_index)
                        .expect("end line index should be within file"),
                    start_column: files
                        .column_number(&l.file, start_line_index, l.span.start)
                        .expect("start column should be within file"),
                    end_column: files
                        .column_number(&l.file, end_line_index, l.span.end)
                        .expect("end column should be within file"),
                    level: self.severity.into(),
                    message: l.message.clone().expect("message should exist"),
                    title: self.message.clone(),
                })
            })
            .collect()
    }

    #[cfg(feature = "lsp")]
    pub fn to_lsp(
        &self,
        files: &WorkspaceFiles,
    ) -> Vec<(WorkspacePath, tower_lsp::lsp_types::Diagnostic)> {
        use tower_lsp::lsp_types::{DiagnosticSeverity, DiagnosticTag, Url};

        let mut diags = Vec::new();
        // One diagnostic per primary label. A secondary label is context for
        // the primary - "previous definition here" and the like - and carries
        // its own message, so emitting it as its own diagnostic would repeat
        // the parent's message somewhere it does not apply. If a code somehow
        // has no primary label, fall back to all of them rather than dropping
        // the diagnostic entirely.
        let has_primary = self
            .labels
            .iter()
            .any(|label| label.style == LabelStyle::Primary);
        for label in &self.labels {
            if has_primary && label.style != LabelStyle::Primary {
                continue;
            }
            let range = lsp_range(files, label);
            diags.push((
                label.file().clone(),
                tower_lsp::lsp_types::Diagnostic {
                    range,
                    severity: Some(severity_to_lsp(self.severity)),
                    code: Some(tower_lsp::lsp_types::NumberOrString::String(
                        self.code.clone(),
                    )),
                    source: Some("hemtt".to_string()),
                    message: self.lsp_message(label),
                    related_information: None,
                    tags: self
                        .unnecessary
                        .iter()
                        .any(|other| other.file == label.file && other.span == label.span)
                        .then(|| vec![DiagnosticTag::UNNECESSARY]),
                    code_description: self.link.as_ref().and_then(|link| {
                        Url::parse(&format!("https://hemtt.dev{link}")).map_or(None, |href| {
                            Some(tower_lsp::lsp_types::CodeDescription { href })
                        })
                    }),
                    data: None,
                },
            ));
        }
        for label in &self.unnecessary {
            let range = lsp_range(files, label);
            if diags
                .iter()
                .any(|(file, diag)| *file == label.file && diag.range == range)
            {
                continue;
            }
            // editors only fade hints, anything more severe is also underlined
            diags.push((
                label.file().clone(),
                tower_lsp::lsp_types::Diagnostic {
                    range,
                    severity: Some(DiagnosticSeverity::HINT),
                    code: Some(tower_lsp::lsp_types::NumberOrString::String(
                        self.code.clone(),
                    )),
                    source: Some("hemtt".to_string()),
                    message: self.message.clone(),
                    tags: Some(vec![DiagnosticTag::UNNECESSARY]),
                    ..tower_lsp::lsp_types::Diagnostic::default()
                },
            ));
        }
        diags
    }
}

/// If all of the code comes from one macro, or the label stops before the macro that the code ends in
fn is_cut_by_macro(start: &Mapping, end: &Mapping, last: Option<&Mapping>) -> bool {
    last.is_some_and(|last| {
        last.was_macro()
            && (end.original_start() <= last.original_start()
                || (start.was_macro()
                    && start.source() == last.source()
                    && start.original_start() == last.original_start()))
    })
}

#[cfg(feature = "lsp")]
fn lsp_range(files: &WorkspaceFiles, label: &Label) -> tower_lsp::lsp_types::Range {
    let position = |offset| {
        let line = files.line_index(&label.file, offset).unwrap_or(0);
        #[allow(clippy::cast_possible_truncation)]
        tower_lsp::lsp_types::Position {
            line: line as u32,
            character: files.column_number(&label.file, line, offset).unwrap_or(1) as u32 - 1,
        }
    };
    tower_lsp::lsp_types::Range {
        start: position(label.span.start),
        end: position(label.span.end),
    }
}

#[cfg(feature = "lsp")]
impl Diagnostic {
    /// The message, followed by what the terminal output would show around
    /// it: the label's own message, then any help, notes and suggestions.
    /// Editors only show the message, so without these an LSP diagnostic says
    /// less than the same diagnostic on the command line.
    fn lsp_message(&self, label: &Label) -> String {
        use std::fmt::Write;
        let mut message = self.message.clone();
        if let Some(label_message) = &label.message
            && !label_message.is_empty()
            && label_message != &self.message
        {
            message.push('\n');
            message.push_str(label_message);
        }
        for (kind, lines) in [
            ("help", &self.help),
            ("note", &self.notes),
            ("try", &self.suggestions),
        ] {
            for line in lines {
                let _ = write!(message, "\n{kind}: {line}");
            }
        }
        // help text colours code for the terminal, which an editor would
        // show as garbage
        String::from_utf8(strip_ansi_escapes::strip(message.as_bytes())).unwrap_or(message)
    }
}

#[cfg(feature = "lsp")]
const fn severity_to_lsp(severity: Severity) -> tower_lsp::lsp_types::DiagnosticSeverity {
    match severity {
        Severity::Error | Severity::Bug => tower_lsp::lsp_types::DiagnosticSeverity::ERROR,
        Severity::Warning => tower_lsp::lsp_types::DiagnosticSeverity::WARNING,
        Severity::Help | Severity::Note => tower_lsp::lsp_types::DiagnosticSeverity::INFORMATION,
    }
}

#[cfg(all(test, feature = "lsp"))]
mod tests {
    use super::{Diagnostic, Label};
    use crate::{
        Workspace, WorkspacePath,
        reporting::{Severity, files::WorkspaceFiles},
    };

    fn file(contents: &str) -> WorkspacePath {
        use std::io::Write;
        let workspace = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("workspace");
        let path = workspace.join("test.hpp").expect("join");
        let mut handle = path.create_file().expect("create");
        handle.write_all(contents.as_bytes()).expect("write");
        drop(handle);
        path
    }

    /// A secondary label is context for the primary, not a diagnostic of its
    /// own - emitting it as one repeats the parent message somewhere it does
    /// not apply. `PW1` marked the previous definition "redefining macro".
    #[test]
    fn secondary_labels_are_not_their_own_diagnostic() {
        let path = file("line one\nline two\nline three\n");
        let diag = Diagnostic::new("PW1", "redefining macro")
            .set_severity(Severity::Warning)
            .with_label(Label::primary(path.clone(), 9..17))
            .with_label(Label::secondary(path, 0..8).with_message("previous definition here"));

        let lsp = diag.to_lsp(&WorkspaceFiles::new());
        assert_eq!(lsp.len(), 1, "{lsp:?}");
        assert_eq!(lsp[0].1.range.start.line, 1, "should be the primary label");
        assert_eq!(lsp[0].1.message, "redefining macro");
    }

    /// The warning stays on the first statement, all of what is unreachable is only faded
    #[test]
    fn unnecessary_code_is_faded() {
        use tower_lsp::lsp_types::{DiagnosticSeverity, DiagnosticTag, Position};
        let path = file("throw 1;\nhint 1;\nhint 2;\n");
        let diag = Diagnostic::new("L-S66", "code is never reached")
            .set_severity(Severity::Warning)
            .with_label(Label::primary(path.clone(), 9..15))
            .with_unnecessary(Label::primary(path, 9..24));
        let lsp = diag.to_lsp(&WorkspaceFiles::new());
        assert_eq!(lsp.len(), 2, "{lsp:?}");
        assert_eq!(lsp[0].1.severity, Some(DiagnosticSeverity::WARNING));
        assert_eq!(lsp[0].1.tags, None);
        assert_eq!(lsp[1].1.severity, Some(DiagnosticSeverity::HINT));
        assert_eq!(lsp[1].1.tags, Some(vec![DiagnosticTag::UNNECESSARY]));
        assert_eq!(lsp[1].1.range.start, Position::new(1, 0));
        assert_eq!(lsp[1].1.range.end, Position::new(2, 7));
    }

    /// Nothing to add when all of it is already labelled
    #[test]
    fn unnecessary_label_is_tagged() {
        use tower_lsp::lsp_types::DiagnosticTag;
        let path = file("private _a = 1;\n");
        let diag = Diagnostic::new("L-S14", "Unused variable `_a`")
            .with_label(Label::primary(path, 8..10))
            .set_unnecessary();
        let lsp = diag.to_lsp(&WorkspaceFiles::new());
        assert_eq!(lsp.len(), 1, "{lsp:?}");
        assert_eq!(lsp[0].1.tags, Some(vec![DiagnosticTag::UNNECESSARY]));
    }

    /// The editor only shows the message, so the help and notes the terminal
    /// would print around it are carried in it.
    #[test]
    fn message_carries_label_help_and_notes() {
        let path = file("line one\n");
        let mut diag = Diagnostic::new("X", "problem")
            .with_label(Label::primary(path, 0..4).with_message("this one"));
        diag.help.push("do this".to_string());
        diag.notes.push("because".to_string());
        let lsp = diag.to_lsp(&WorkspaceFiles::new());
        assert_eq!(
            lsp[0].1.message,
            "problem\nthis one\nhelp: do this\nnote: because"
        );
    }

    /// An unsaved buffer differs from the file on disk; positions must come
    /// from the content that was checked.
    #[test]
    fn positions_come_from_the_checked_content() {
        let path = file("one\n");
        let database = crate::SourceDatabase::new();
        let id = database.file_id(&path);
        database.set_overlay(id, "added\nlines\none\n", 1);
        let diag = Diagnostic::new("X", "problem").with_label(Label::primary(path, 12..15));
        let lsp = diag.to_lsp(&WorkspaceFiles::with_database(database));
        assert_eq!(lsp[0].1.range.start.line, 2);
        assert_eq!(lsp[0].1.range.end.character, 3);
    }

    /// Help text colours code for the terminal; the editor gets plain text.
    #[test]
    fn message_has_no_terminal_colours() {
        let path = file("line one\n");
        let mut diag = Diagnostic::new("X", "problem").with_label(Label::primary(path, 0..4));
        diag.help
            .push(format!("add a semicolon {}", super::Yellow.paint(";")));
        let lsp = diag.to_lsp(&WorkspaceFiles::new());
        assert_eq!(lsp[0].1.message, "problem\nhelp: add a semicolon ;");
    }

    /// Two primaries are two separate places the same problem occurs.
    #[test]
    fn every_primary_label_is_a_diagnostic() {
        let path = file("line one\nline two\nline three\n");
        let diag = Diagnostic::new("X", "problem")
            .with_label(Label::primary(path.clone(), 0..8))
            .with_label(Label::primary(path, 9..17));
        assert_eq!(diag.to_lsp(&WorkspaceFiles::new()).len(), 2);
    }

    /// Without a primary the diagnostic would otherwise vanish.
    #[test]
    fn secondary_only_still_reports() {
        let path = file("line one\n");
        let diag = Diagnostic::new("X", "problem").with_label(Label::secondary(path, 0..8));
        assert_eq!(diag.to_lsp(&WorkspaceFiles::new()).len(), 1);
    }
}
