use std::{collections::HashMap, ops::Range, rc::Rc, sync::RwLock};

use codespan_reporting::files;

use crate::{SourceDatabase, WorkspacePath};

#[derive(Debug, Clone)]
pub struct WorkspaceFile {
    /// The source code of the file.
    source: Rc<str>,
    /// The starting byte indices in the source code.
    line_starts: Rc<[usize]>,
}

impl WorkspaceFile {
    fn line_start(&self, line_index: usize) -> Result<usize, files::Error> {
        use std::cmp::Ordering;

        match line_index.cmp(&self.line_starts.len()) {
            Ordering::Less => Ok(*self
                .line_starts
                .get(line_index)
                .expect("failed despite previous check")),
            Ordering::Equal => Ok(self.source.len()),
            Ordering::Greater => Err(files::Error::LineTooLarge {
                given: line_index,
                max: self.line_starts.len() - 1,
            }),
        }
    }
}

#[allow(clippy::module_name_repetitions)]
#[derive(Default)]
pub struct WorkspaceFiles {
    cache: RwLock<HashMap<WorkspacePath, WorkspaceFile>>,
    sources: Option<SourceDatabase>,
}

impl WorkspaceFiles {
    /// Create a new `WorkspaceFiles` instance.
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: RwLock::new(HashMap::with_capacity(1024)),
            sources: None,
        }
    }

    /// Create a `WorkspaceFiles` instance that resolves file contents through
    /// `sources` (preferring any in-memory overlays) before falling back to the
    /// workspace VFS.
    #[must_use]
    pub fn with_sources(sources: SourceDatabase) -> Self {
        Self {
            cache: RwLock::new(HashMap::new()),
            sources: Some(sources),
        }
    }

    /// Get the file corresponding to the given id.
    fn get(&self, file_id: &WorkspacePath) -> WorkspaceFile {
        if let Some(file) = self
            .cache
            .read()
            .expect("failed to lock workspace files cache")
            .get(file_id)
        {
            return file.clone();
        }
        let source = self
            .sources
            .as_ref()
            .and_then(|sources| {
                sources
                    .source_for_path(file_id)
                    .ok()
                    .map(|(_, snapshot)| snapshot.content().to_string())
            })
            .unwrap_or_else(|| file_id.read_to_string().unwrap_or_default());
        let line_starts = source
            .split('\n')
            .scan(0, |pos, line| {
                let start = *pos;
                *pos += line.len() + 1;
                Some(start)
            })
            .collect();
        let file = WorkspaceFile {
            source: source.into(),
            line_starts,
        };
        let mut cache = self
            .cache
            .write()
            .expect("failed to lock workspace files cache");
        cache.entry(file_id.clone()).or_insert(file).clone()
    }
}

impl<'files> files::Files<'files> for WorkspaceFiles {
    type FileId = &'files WorkspacePath;

    type Name = &'files str;

    type Source = Rc<str>;

    fn name(&'files self, id: Self::FileId) -> Result<Self::Name, files::Error> {
        Ok(id.data.path.as_str().trim_start_matches('/'))
    }

    fn source(&'files self, id: Self::FileId) -> Result<Self::Source, files::Error> {
        Ok(self.get(id).source)
    }

    fn line_index(&self, file_id: Self::FileId, byte_index: usize) -> Result<usize, files::Error> {
        self.get(file_id)
            .line_starts
            .binary_search(&byte_index)
            .or_else(|next_line| Ok(next_line - 1))
    }

    fn line_range(
        &self,
        file_id: Self::FileId,
        line_index: usize,
    ) -> Result<Range<usize>, files::Error> {
        let file = self.get(file_id);
        let line_start = file.line_start(line_index)?;
        let next_line_start = file.line_start(line_index + 1)?;

        Ok(line_start..next_line_start)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::Write;

    use codespan_reporting::files::Files;

    use super::WorkspaceFiles;
    use crate::{SourceDatabase, Workspace, WorkspacePath};

    fn write_memory_file(name: &str, contents: &str) -> WorkspacePath {
        let workspace = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .unwrap();
        let path = workspace.join(name).unwrap();
        path.create_file()
            .unwrap()
            .write_all(contents.as_bytes())
            .unwrap();
        path
    }

    #[test]
    fn with_sources_uses_overlay_over_vfs() {
        let path = write_memory_file("test.sqf", "first line\n");
        let sources = SourceDatabase::new();
        let id = sources.file_id(&path);
        sources.set_overlay(id, "inserted 1\ninserted 2\nfirst line\n", 1);

        let files = WorkspaceFiles::with_sources(sources);
        assert_eq!(
            &*files.source(&path).unwrap(),
            "inserted 1\ninserted 2\nfirst line\n"
        );
        // "first line" now starts at byte 22 -> line index 2 (0-based)
        assert_eq!(files.line_index(&path, 22).unwrap(), 2);
    }

    #[test]
    fn with_sources_falls_back_to_vfs_when_no_overlay() {
        let path = write_memory_file("test.sqf", "disk line 0\ndisk line 1\n");
        let sources = SourceDatabase::new();

        let files = WorkspaceFiles::with_sources(sources);
        assert_eq!(&*files.source(&path).unwrap(), "disk line 0\ndisk line 1\n");
        assert_eq!(files.line_index(&path, 12).unwrap(), 1);
    }

    #[cfg(feature = "lsp")]
    #[test]
    fn to_lsp_reflects_overlay_inserts_and_deletes() {
        use crate::reporting::{Diagnostic, Label};

        let disk = "line 0\nline 1\nprivate _err = 1;\n";
        let path = write_memory_file("script.sqf", disk);
        let sources = SourceDatabase::new();
        let id = sources.file_id(&path);

        // Insert two lines above `_err` in the unsaved overlay
        let inserted = "added 0\nadded 1\nline 0\nline 1\nprivate _err = 1;\n";
        sources.set_overlay(id, inserted, 1);
        let err_start = inserted.find("_err").unwrap();
        let err_end = err_start + "_err".len();
        let diag = Diagnostic::new("L-S13", "undefined")
            .with_label(Label::primary(path.clone(), err_start..err_end));

        let lsp = diag.to_lsp(&WorkspaceFiles::with_sources(sources.clone()));
        assert_eq!(lsp.len(), 1);
        assert_eq!(lsp[0].1.range.start.line, 4);
        assert_eq!(lsp[0].1.range.start.character, 8);
        assert_eq!(lsp[0].1.range.end.line, 4);
        assert_eq!(lsp[0].1.range.end.character, 12);

        // Delete lines above `_err` in a newer overlay
        let deleted = "private _err = 1;\n";
        sources.set_overlay(id, deleted, 2);
        let err_start = deleted.find("_err").unwrap();
        let err_end = err_start + "_err".len();
        let diag = Diagnostic::new("L-S13", "undefined")
            .with_label(Label::primary(path, err_start..err_end));

        let lsp = diag.to_lsp(&WorkspaceFiles::with_sources(sources));
        assert_eq!(lsp.len(), 1);
        assert_eq!(lsp[0].1.range.start.line, 0);
        assert_eq!(lsp[0].1.range.start.character, 8);
        assert_eq!(lsp[0].1.range.end.line, 0);
        assert_eq!(lsp[0].1.range.end.character, 12);
    }
}
