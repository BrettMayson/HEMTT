//! A list of what is already reported in a project, so only new reports are shown

use std::{collections::BTreeMap, path::Path, sync::Arc};

use hemtt_workspace::reporting::{Code, Diagnostic, Severity, WorkspaceFiles};
use serde::{Deserialize, Serialize};

use crate::{error::Error, report::Report};

const VERSION: u32 = 1;

/// How many entries are listed when they are stale
const LISTED: usize = 10;

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    version: u32,
    entries: Vec<Entry>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    #[serde(flatten)]
    key: Key,
    /// How many times it is reported
    count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
/// What makes two reports the same
///
/// There is no line number, as that changes with every edit above it
struct Key {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    file: String,
    code: String,
    message: String,
    /// The line of code, without its indentation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    source: String,
}

impl Key {
    fn new(code: &Arc<dyn Code>, files: &WorkspaceFiles) -> Self {
        let diagnostic = code.diagnostic();
        let label = diagnostic.as_ref().and_then(|diagnostic| {
            diagnostic
                .labels
                .iter()
                .find(|label| label.is_primary())
                .or_else(|| diagnostic.labels.first())
        });
        let source = label.and_then(|label| {
            let line = files.line_at(label.file(), label.range().start)?;
            Some(line.trim().to_string())
        });
        Self {
            file: label.map_or_else(String::new, |label| {
                label.file().as_str().trim_start_matches('/').to_string()
            }),
            code: code.ident().to_string(),
            message: sorted_lines(&code.message()),
            source: source.unwrap_or_default(),
        }
    }
}

impl Key {
    /// Messages used to start with an uppercase letter, a baseline can be from before that
    fn comparable(mut self) -> Self {
        if let Some(first) = self.message.get_mut(..1) {
            first.make_ascii_lowercase();
        }
        self
    }
}

/// Some messages end with a list that is in a different order every time
fn sorted_lines(message: &str) -> String {
    let mut lines: Vec<&str> = message.lines().collect();
    if let Some(list) = lines.get_mut(1..) {
        list.sort_unstable();
    }
    lines.join("\n")
}

impl Baseline {
    /// Everything that is reported, except for errors
    #[must_use]
    pub fn from_report(report: &Report) -> Self {
        let files = report.files();
        let mut counts: BTreeMap<Key, usize> = BTreeMap::new();
        for code in report.codes_reported() {
            if code.severity() != Severity::Error {
                *counts.entry(Key::new(&code, &files)).or_default() += 1;
            }
        }
        Self {
            version: VERSION,
            entries: counts
                .into_iter()
                .map(|(key, count)| Entry { key, count })
                .collect(),
        }
    }

    /// Read a baseline from a file
    ///
    /// # Errors
    /// [`Error`] if the file can't be read, or isn't a baseline
    pub fn read(path: &Path) -> Result<Self, Error> {
        let baseline: Self = serde_json::from_str(&fs_err::read_to_string(path)?)
            .map_err(|e| Error::Baseline(path.display().to_string(), e.to_string()))?;
        if baseline.version != VERSION {
            return Err(Error::Baseline(
                path.display().to_string(),
                format!("version {} is not supported", baseline.version),
            ));
        }
        Ok(baseline)
    }

    /// Write the baseline to a file
    ///
    /// # Errors
    /// [`Error`] if the file can't be written
    pub fn write(&self, path: &Path) -> Result<(), Error> {
        let mut json = serde_json::to_string_pretty(self)
            .map_err(|e| Error::Baseline(path.display().to_string(), e.to_string()))?;
        json.push('\n');
        fs_err::write(path, json)?;
        Ok(())
    }

    #[must_use]
    /// The number of reports
    pub fn len(&self) -> usize {
        self.entries.iter().map(|entry| entry.count).sum()
    }

    #[must_use]
    /// Returns `true` if nothing was reported
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Remove everything from the report that is in the baseline, and report
    /// what is in the baseline but isn't reported anymore
    pub fn apply(self, report: &mut Report) {
        let mut remaining: BTreeMap<Key, usize> = self
            .entries
            .into_iter()
            .map(|entry| (entry.key.comparable(), entry.count))
            .collect();
        let files = report.files();
        let mut hidden = 0;
        let reported = report.codes_reported().len();
        report.retain(|code| {
            if code.severity() == Severity::Error {
                return true;
            }
            match remaining.get_mut(&Key::new(code, &files).comparable()) {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    hidden += 1;
                    false
                }
                _ => true,
            }
        });
        info!("{hidden} of {reported} reports are in the baseline");
        // The checks stop after an error, so the rest isn't known
        if !report.errors().is_empty() {
            return;
        }
        remaining.retain(|_, count| *count > 0);
        if !remaining.is_empty() {
            report.push(Arc::new(StaleBaseline { entries: remaining }));
        }
    }
}

pub struct StaleBaseline {
    entries: BTreeMap<Key, usize>,
}

impl Code for StaleBaseline {
    fn ident(&self) -> &'static str {
        "BCCW1"
    }

    fn severity(&self) -> Severity {
        Severity::Warning
    }

    fn message(&self) -> String {
        let total: usize = self.entries.values().sum();
        let mut lines = vec![format!(
            "{total} report{} in the baseline no longer exist{}:",
            if total == 1 { "" } else { "s" },
            if total == 1 { "s" } else { "" },
        )];
        lines.extend(self.entries.iter().take(LISTED).map(|(key, count)| {
            format!(
                "  {}{} {}{}",
                if key.file.is_empty() {
                    String::new()
                } else {
                    format!("{}: ", key.file)
                },
                key.code,
                key.message.lines().next().unwrap_or_default(),
                if *count > 1 {
                    format!(" ({count} times)")
                } else {
                    String::new()
                }
            )
        }));
        if self.entries.len() > LISTED {
            lines.push(format!("  and {} more", self.entries.len() - LISTED));
        }
        lines.join("\n")
    }

    fn help(&self) -> Option<String> {
        Some("update it with `hemtt check --baseline-write <FILE>`".to_string())
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

#[cfg(test)]
mod tests {
    use super::sorted_lines;

    #[test]
    fn lists_in_messages() {
        assert_eq!(sorted_lines("missing:\n  b\n  a"), "missing:\n  a\n  b");
        assert_eq!(sorted_lines("one line"), "one line");
        assert_eq!(sorted_lines(""), "");
    }
}
