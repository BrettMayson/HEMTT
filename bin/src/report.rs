use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{BufWriter, Write},
    sync::Arc,
};

use hemtt_workspace::{
    WorkspacePath,
    reporting::{Code, Codes, Severity, WorkspaceFiles},
};

use crate::Error;

#[derive(Debug, Default)]
pub struct Report {
    codes: Codes,
    error_on_all: bool,
    /// Files that were replaced after they were checked
    sources: HashMap<WorkspacePath, String>,
}

impl Report {
    #[must_use]
    pub fn new() -> Self {
        Self {
            codes: Vec::new(),
            error_on_all: false,
            sources: HashMap::new(),
        }
    }

    #[must_use]
    pub const fn with_error_on_all(mut self, error_on_all: bool) -> Self {
        self.error_on_all = error_on_all;
        self
    }

    /// Write the report to the `ci_annotations.txt` file for GitHub Actions
    ///
    /// # Errors
    /// [`std::io::Error`] if the file cannot be opened
    pub fn write_ci_annotations(&self) -> Result<(), Error> {
        trace!("writing ci annotations to .hemttout/ci_annotations.txt");
        let mut ci_annotation = BufWriter::new(
            OpenOptions::new()
                .append(true)
                .open(".hemttout/ci_annotations.txt")?,
        );
        let workspace_files = self.files();
        let mut wrote = 0;
        for code in self
            .helps(WithIncludes::No)
            .iter()
            .chain(self.warnings(WithIncludes::No).iter())
            .chain(self.errors().iter())
        {
            if let Some(diag) = code.diagnostic() {
                let annotations = diag.to_annotations(&workspace_files);
                for annotation in annotations {
                    ci_annotation.write_all(annotation.line().as_bytes())?;
                    wrote += 1;
                }
            } else {
                trace!("Code {} does not have a diagnostic, skipping", code.ident());
            }
        }
        trace!(
            "wrote {} ci annotations to .hemttout/ci_annotations.txt",
            wrote
        );
        Ok(())
    }
    /// Get all reported codes (warnings, errors, helps) (including includes based on env var)
    #[must_use]
    pub fn codes_reported(&self) -> Vec<Arc<dyn Code>> {
        let with_includes = if std::env::var("HEMTT_REPORT_WITH_INCLUDES") == Ok("true".to_string())
        {
            WithIncludes::Yes
        } else {
            WithIncludes::No
        };
        self.helps(with_includes)
            .iter()
            .chain(self.warnings(with_includes).iter())
            .chain(self.errors().iter())
            .cloned()
            .collect::<Vec<_>>()
    }

    pub fn write_to_stdout(&self) {
        let workspace_files = self.files();
        for code in self.codes_reported() {
            if let Some(diag) = code.diagnostic() {
                eprintln!("{}", diag.to_string(&workspace_files));
            }
        }
    }

    #[must_use]
    /// The files as they were when they were checked
    pub fn files(&self) -> WorkspaceFiles {
        WorkspaceFiles::new().with_sources(&self.sources)
    }

    /// Only keep the codes that match
    pub fn retain(&mut self, keep: impl FnMut(&Arc<dyn Code>) -> bool) {
        self.codes.retain(keep);
    }

    pub fn merge(&mut self, other: Self) {
        self.codes.extend(other.codes);
        self.sources.extend(other.sources);
    }

    /// Keep the content of a file that is about to be replaced, so the codes
    /// for it still show what was checked
    pub fn keep_source(&mut self, path: WorkspacePath, source: String) {
        self.sources.insert(path, source);
    }

    #[must_use]
    /// Returns `true` if nothing was reported
    pub const fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    pub fn push(&mut self, warning: Arc<dyn Code>) {
        self.codes.push(warning);
    }

    pub fn extend(&mut self, codes: Vec<Arc<dyn Code>>) {
        self.codes.extend(codes);
    }

    #[must_use]
    pub fn errors(&self) -> Vec<Arc<dyn Code>> {
        filter_codes(&self.codes, Severity::Error, WithIncludes::Yes)
    }

    #[must_use]
    pub fn warnings(&self, includes: WithIncludes) -> Vec<Arc<dyn Code>> {
        filter_codes(&self.codes, Severity::Warning, includes)
    }

    #[must_use]
    pub fn helps(&self, includes: WithIncludes) -> Vec<Arc<dyn Code>> {
        let mut help = filter_codes(&self.codes, Severity::Help, includes);
        help.extend(filter_codes(&self.codes, Severity::Note, includes));
        help
    }

    #[must_use]
    /// Returns `true` if there are any errors
    pub fn failed(&self) -> bool {
        if self.error_on_all {
            !self.codes_reported().is_empty()
        } else {
            !self.errors().is_empty()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WithIncludes {
    Yes,
    No,
}

fn filter_codes(
    codes: &[Arc<dyn Code>],
    severity: Severity,
    includes: WithIncludes,
) -> Vec<Arc<dyn Code>> {
    codes
        .iter()
        .filter(|c| c.severity() == severity)
        .filter(|c| {
            if includes == WithIncludes::Yes {
                true
            } else {
                !c.include()
                    && c.diagnostic().is_none_or(|d| {
                        d.labels.is_empty() || !d.labels.iter().all(|l| l.file().is_include())
                    })
            }
        })
        .cloned()
        .collect::<Vec<_>>()
}
