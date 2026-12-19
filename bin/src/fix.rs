//! Apply the suggestions of a report to the files of the project

use std::{collections::BTreeMap, path::PathBuf};

use hemtt_workspace::reporting::{Applicability, Fix};

use crate::{Error, report::Report};

/// The content of the files before they were changed
#[derive(Debug, Default)]
pub struct Applied {
    original: BTreeMap<PathBuf, String>,
    count: usize,
}

impl Applied {
    #[must_use]
    /// The number of suggestions that were applied
    pub const fn count(&self) -> usize {
        self.count
    }

    /// Write the files as they were before
    ///
    /// # Errors
    /// [`Error`] if a file can't be written
    pub fn undo(self) -> Result<(), Error> {
        for (path, content) in self.original {
            fs_err::write(path, content)?;
        }
        Ok(())
    }
}

/// Apply the suggestions that always do the same as the code they replace,
/// or all of them with `maybe`.
///
/// Suggestions for the same code are left for the next time.
///
/// # Errors
/// [`Error`] if a file can't be written
pub fn apply(report: &Report, maybe: bool) -> Result<Applied, Error> {
    let workspace_files = report.files();
    let mut fixes: BTreeMap<PathBuf, Vec<Fix>> = BTreeMap::new();
    for diagnostic in report
        .codes_reported()
        .iter()
        .filter_map(|code| code.diagnostic())
    {
        let Some(fix) = Fix::of(&diagnostic, &workspace_files) else {
            continue;
        };
        if fix.file.is_include()
            || (fix.applicability != Applicability::Always && !maybe)
            || has_comment(&fix.original)
        {
            continue;
        }
        let path = PathBuf::from(fix.file.as_str().trim_start_matches('/'));
        // Only files that are still what was checked
        if fs_err::read(&path)
            .ok()
            .is_none_or(|content| content != workspace_files.content(&fix.file).as_bytes())
        {
            continue;
        }
        fixes.entry(path).or_default().push(fix);
    }

    let mut applied = Applied::default();
    for (path, mut fixes) in fixes {
        let original = fs_err::read_to_string(&path)?;
        fixes.sort_by_key(|fix| (fix.range.start, fix.range.end));
        let mut content = String::with_capacity(original.len());
        let mut end = 0;
        for fix in fixes {
            // a header is checked again for every file that includes it
            if fix.range.start < end {
                continue;
            }
            content.push_str(&original[end..fix.range.start]);
            content.push_str(&fix.replacement);
            end = fix.range.end;
            applied.count += 1;
        }
        content.push_str(&original[end..]);
        fs_err::write(&path, content)?;
        applied.original.insert(path, original);
    }
    Ok(applied)
}

/// A suggestion doesn't have the comments of the code it replaces
fn has_comment(code: &str) -> bool {
    code.contains("//") || code.contains("/*")
}
