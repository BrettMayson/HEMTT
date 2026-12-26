//! Reports for other programs to read

use codespan_reporting::files::Files;
use hemtt_workspace::reporting::{Diagnostic, Fix, Label, Severity, WorkspaceFiles};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{Error, report::Report};

/// Increased when something is removed or changes its meaning
const VERSION: u32 = 1;

const BOOK: &str = "https://hemtt.dev";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    #[default]
    /// Text for people
    Human,
    /// JSON, for scripts and AI agents
    Json,
    /// SARIF, for code scanning on GitHub and other tools
    Sarif,
}

impl Format {
    #[must_use]
    /// Only the report is written to stdout, logs go to stderr
    pub const fn is_machine(self) -> bool {
        !matches!(self, Self::Human)
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Document {
    version: u32,
    success: bool,
    errors: usize,
    warnings: usize,
    helps: usize,
    reports: Vec<Entry>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Entry {
    code: String,
    severity: &'static str,
    message: String,
    /// `None` when it isn't about one place, like a missing project file
    #[serde(flatten)]
    location: Option<Location>,
    help: Vec<String>,
    notes: Vec<String>,
    /// For people, can be only an example, or not fit the location exactly
    suggestions: Vec<String>,
    /// Can be applied as it is
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<Replacement>,
    /// Other places that have to do with it, like where something is first defined
    related: Vec<Location>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
/// Lines and columns start at 1, the end is the first character that isn't part of it
struct Location {
    file: String,
    line: usize,
    column: usize,
    end_line: usize,
    end_column: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    label: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
/// Code to replace, the range can be more than what is reported
struct Replacement {
    file: String,
    line: usize,
    column: usize,
    end_line: usize,
    end_column: usize,
    #[serde(rename = "replacement")]
    text: String,
}

impl Replacement {
    fn new(diagnostic: &Diagnostic, files: &WorkspaceFiles) -> Option<Self> {
        let fix = Fix::of(diagnostic, files)?;
        let start = files.location(&fix.file, fix.range.start).ok()?;
        let end = files.location(&fix.file, fix.range.end).ok()?;
        Some(Self {
            file: fix.file.as_str().trim_start_matches('/').to_string(),
            line: start.line_number,
            column: start.column_number,
            end_line: end.line_number,
            end_column: end.column_number,
            text: fix.replacement,
        })
    }
}

impl Location {
    fn new(label: &Label, files: &WorkspaceFiles) -> Option<Self> {
        let file = label.file();
        let start = files.location(file, label.range().start).ok()?;
        let end = files.location(file, label.range().end).unwrap_or(start);
        Some(Self {
            file: file.as_str().trim_start_matches('/').to_string(),
            line: start.line_number,
            column: start.column_number,
            end_line: end.line_number,
            end_column: end.column_number,
            label: plain(label.message().unwrap_or_default()),
        })
    }
}

impl Entry {
    fn new(diagnostic: &Diagnostic, files: &WorkspaceFiles) -> Self {
        let mut locations = diagnostic
            .labels
            .iter()
            .filter_map(|label| Some((label.is_primary(), Location::new(label, files)?)))
            .collect::<Vec<_>>();
        let first = locations
            .iter()
            .position(|(primary, _)| *primary)
            .unwrap_or_default();
        let location = (!locations.is_empty()).then(|| locations.remove(first).1);
        Self {
            code: diagnostic.code.clone(),
            severity: match diagnostic.severity {
                Severity::Bug | Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Help | Severity::Note => "help",
            },
            message: plain(&diagnostic.message),
            location,
            help: diagnostic.help.iter().map(|text| plain(text)).collect(),
            notes: diagnostic.notes.iter().map(|text| plain(text)).collect(),
            suggestions: diagnostic.suggestions.clone(),
            fix: Replacement::new(diagnostic, files),
            related: locations
                .into_iter()
                .map(|(_, location)| location)
                .collect(),
            url: diagnostic.link.as_ref().map(|link| format!("{BOOK}{link}")),
        }
    }
}

/// Some messages are coloured for the terminal
fn plain(text: &str) -> String {
    String::from_utf8(strip_ansi_escapes::strip(text.as_bytes()))
        .unwrap_or_else(|_| text.to_string())
}

impl Document {
    fn new(report: &Report) -> Self {
        let files = report.files();
        let reports = report
            .codes_reported()
            .iter()
            .filter_map(|code| code.diagnostic())
            .map(|diagnostic| Entry::new(&diagnostic, &files))
            .collect::<Vec<_>>();
        let count = |severity| {
            reports
                .iter()
                .filter(|entry| entry.severity == severity)
                .count()
        };
        Self {
            version: VERSION,
            success: !report.failed(),
            errors: count("error"),
            warnings: count("warning"),
            helps: count("help"),
            reports,
        }
    }

    /// <https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html>
    fn sarif(&self) -> Value {
        let mut rules: Vec<Value> = Vec::new();
        let lints = crate::commands::explain::all();
        for entry in &self.reports {
            if rules.iter().any(|rule| rule["id"] == entry.code) {
                continue;
            }
            let mut rule = json!({ "id": entry.code });
            if let Some(lint) = lints.iter().find(|lint| lint.code == entry.code) {
                rule["name"] = lint.ident.into();
                rule["shortDescription"] = json!({ "text": lint.description });
                rule["help"] = json!({
                    "text": lint.documentation,
                    "markdown": lint.documentation,
                });
            }
            if let Some(url) = &entry.url {
                rule["helpUri"] = url.as_str().into();
            }
            rules.push(rule);
        }
        json!({
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
            "version": "2.1.0",
            "runs": [{
                "tool": { "driver": {
                    "name": "HEMTT",
                    "version": env!("HEMTT_VERSION"),
                    "informationUri": BOOK,
                    "rules": rules,
                }},
                "columnKind": "unicodeCodePoints",
                "results": self.reports.iter().map(Entry::sarif).collect::<Vec<_>>(),
            }],
        })
    }
}

impl Entry {
    fn sarif(&self) -> Value {
        let mut text = self.message.clone();
        let label = self.location.as_ref().map(|location| &location.label);
        for line in label
            .filter(|label| !label.is_empty())
            .into_iter()
            .chain(&self.help)
            .chain(&self.notes)
        {
            text.push('\n');
            text.push_str(line);
        }
        for suggestion in &self.suggestions {
            text.push_str("\ntry: ");
            text.push_str(suggestion);
        }
        // GitHub needs a location for everything
        let location = self.location.as_ref().map_or_else(
            || json!({ "physicalLocation": { "artifactLocation": { "uri": ".hemtt/project.toml" } } }),
            Location::sarif,
        );
        json!({
            "ruleId": self.code,
            "level": if self.severity == "help" { "note" } else { self.severity },
            "message": { "text": text },
            "locations": [location],
            "relatedLocations": self.related.iter().map(Location::sarif).collect::<Vec<_>>(),
        })
    }
}

impl Location {
    fn sarif(&self) -> Value {
        let mut location = json!({
            "physicalLocation": {
                "artifactLocation": { "uri": uri(&self.file) },
                "region": {
                    "startLine": self.line,
                    "startColumn": self.column,
                    "endLine": self.end_line,
                    "endColumn": self.end_column,
                },
            },
        });
        if !self.label.is_empty() {
            location["message"] = json!({ "text": self.label });
        }
        location
    }
}

/// A relative path as a URI
fn uri(path: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~$()".contains(&byte) {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The report as JSON or SARIF
///
/// # Errors
/// If it can't be serialized
pub fn machine(report: &Report, format: Format) -> Result<String, Error> {
    let document = Document::new(report);
    Ok(match format {
        Format::Sarif => serde_json::to_string(&document.sarif())?,
        Format::Human | Format::Json => serde_json::to_string(&document)?,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn uri() {
        assert_eq!(
            super::uri("addons/main/$PBOPREFIX$"),
            "addons/main/$PBOPREFIX$"
        );
        assert_eq!(
            super::uri("addons/a b/ü#.sqf"),
            "addons/a%20b/%C3%BC%23.sqf"
        );
    }
}
