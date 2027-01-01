//! Which lines of the project the game runs during `hemtt test --coverage`
//!
//! The compiled SQF is given a marker in front of the first statement of each line, see
//! [`hemtt_sqf::compiler::coverage`]. The source is not changed, so errors are still at the
//! right line. After the tests the mission reports which markers were reached.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt::Write,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use hemtt_sqf::Statements;
use hemtt_workspace::{WorkspacePath, addons::Addon, reporting::Processed};

/// Where the report is written
pub const LCOV: &str = ".hemttout/coverage/lcov.info";

/// The file in the project, and the line in it
type Line = (String, usize);

#[derive(Default)]
pub struct Coverage {
    /// The folder of each addon, ending in `/`
    folders: Vec<String>,
    /// The id of the marker of each line
    lines: Mutex<HashMap<Line, usize>>,
    /// Files the game has to compile itself, without markers
    unmeasured: Mutex<BTreeSet<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Coverage {
    #[must_use]
    pub fn new(addons: &[Addon]) -> Self {
        Self {
            folders: addons.iter().map(|a| format!("{}/", a.folder())).collect(),
            ..Self::default()
        }
    }

    /// The file from the root of the project, if it should be covered by tests
    fn file(&self, path: &WorkspacePath) -> Option<String> {
        let file = path.as_str().trim_start_matches('/');
        self.folders
            .iter()
            .any(|folder| {
                file.strip_prefix(folder.as_str())
                    .is_some_and(|rest| !rest.starts_with("tests/"))
            })
            .then(|| file.to_string())
    }

    /// Add markers to `statements`
    #[must_use]
    pub fn mark(&self, statements: Statements, processed: &Processed) -> Statements {
        statements.with_markers(&mut |offset| {
            let line = self.line(processed, offset)?;
            let mut lines = lock(&self.lines);
            let next = lines.len();
            Some(*lines.entry(line).or_insert(next))
        })
    }

    /// Add the markers that are known to another variant of a file, as only one of the
    /// variants is used by the game
    #[must_use]
    pub fn mark_variant(&self, statements: Statements, processed: &Processed) -> Statements {
        statements.with_markers(&mut |offset| {
            let line = self.line(processed, offset)?;
            lock(&self.lines).get(&line).copied()
        })
    }

    /// The line of the project that is at an offset of a processed file, where a macro is
    /// used and not where it is defined
    fn line(&self, processed: &Processed, offset: usize) -> Option<Line> {
        let position = processed.mapping(offset)?.original();
        Some((self.file(position.path())?, position.start().line()))
    }

    /// The game can't report what it runs of this file
    pub fn unmeasured(&self, path: &WorkspacePath) {
        if let Some(file) = self.file(path) {
            lock(&self.unmeasured).insert(file);
        }
    }

    /// The number of markers, their ids are below this
    #[must_use]
    pub fn markers(&self) -> usize {
        lock(&self.lines).len()
    }

    #[cfg(test)]
    pub(crate) fn marker(&self, file: &str, line: usize) -> Option<usize> {
        lock(&self.lines).get(&(file.to_string(), line)).copied()
    }

    /// The files that were measured, with their lines and if each was reached
    fn files(&self, reached: &HashSet<usize>) -> BTreeMap<String, BTreeMap<usize, bool>> {
        let unmeasured = lock(&self.unmeasured);
        let mut files = BTreeMap::<String, BTreeMap<usize, bool>>::new();
        for ((file, line), id) in lock(&self.lines).iter() {
            if !unmeasured.contains(file) {
                files
                    .entry(file.clone())
                    .or_default()
                    .insert(*line, reached.contains(id));
            }
        }
        drop(unmeasured);
        files
    }

    /// Print the summary, and write [`LCOV`]
    ///
    /// # Errors
    /// [`std::io::Error`] if the report can't be written
    pub fn report(&self, reached: &HashSet<usize>) -> Result<(), std::io::Error> {
        let files = self.files(reached);
        println!("\n{}", self.summary(&files));
        let lcov = Path::new(LCOV);
        if let Some(folder) = lcov.parent() {
            fs_err::create_dir_all(folder)?;
        }
        fs_err::write(lcov, to_lcov(&files))?;
        info!("Wrote the coverage of each line to {LCOV}");
        let unmeasured = lock(&self.unmeasured);
        if !unmeasured.is_empty() {
            warn!(
                "{} files are not in the coverage, the game can't use their compiled SQF, use -v to list them",
                unmeasured.len()
            );
            for file in unmeasured.iter() {
                debug!("no coverage for {file}");
            }
        }
        drop(unmeasured);
        if reached.is_empty() {
            warn!(
                "The game did not run any compiled SQF of the project, functions are only measured when loaded with `compileScript`, `CfgFunctions`, or the `PREP` of CBA"
            );
        }
        Ok(())
    }

    /// The share of lines that were reached in each addon
    fn summary(&self, files: &BTreeMap<String, BTreeMap<usize, bool>>) -> String {
        let mut addons = BTreeMap::<&str, (usize, usize)>::new();
        for (file, lines) in files {
            let folder = self
                .folders
                .iter()
                .filter(|folder| file.starts_with(folder.as_str()))
                .max_by_key(|folder| folder.len())
                .map_or("", |folder| folder.trim_end_matches('/'));
            let (reached, total) = addons.entry(folder).or_default();
            *reached += lines.values().filter(|reached| **reached).count();
            *total += lines.len();
        }
        let width = addons
            .keys()
            .map(|addon| addon.len())
            .max()
            .unwrap_or_default()
            .max("Total".len());
        let mut out = format!("{:<width$}  Covered  Lines\n", "Addon");
        let mut row = |name: &str, reached: usize, total: usize| {
            writeln!(
                out,
                "{name:<width$}  {:>7}  {reached}/{total}",
                percent(reached, total)
            )
            .expect("writing to a string");
        };
        let mut all = (0, 0);
        for (addon, (reached, total)) in addons {
            row(addon, reached, total);
            all.0 += reached;
            all.1 += total;
        }
        row("Total", all.0, all.1);
        out
    }
}

/// Rounded down, so 100% means all of them
fn percent(reached: usize, total: usize) -> String {
    let permille = (reached * 1000).checked_div(total).unwrap_or_default();
    format!("{}.{}%", permille / 10, permille % 10)
}

/// The format most tools for coverage read
fn to_lcov(files: &BTreeMap<String, BTreeMap<usize, bool>>) -> String {
    let mut out = String::new();
    for (file, lines) in files {
        writeln!(out, "TN:\nSF:{file}").expect("writing to a string");
        for (line, reached) in lines {
            writeln!(out, "DA:{line},{}", u8::from(*reached)).expect("writing to a string");
        }
        let reached = lines.values().filter(|reached| **reached).count();
        writeln!(out, "LF:{}\nLH:{reached}\nend_of_record", lines.len())
            .expect("writing to a string");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::percent;

    #[test]
    fn percentages() {
        assert_eq!(percent(0, 0), "0.0%");
        assert_eq!(percent(1, 3), "33.3%");
        assert_eq!(percent(1999, 2000), "99.9%");
        assert_eq!(percent(2, 2), "100.0%");
    }
}
