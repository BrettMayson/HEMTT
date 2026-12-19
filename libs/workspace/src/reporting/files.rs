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
    fn new(source: String) -> Self {
        let line_starts = source
            .split('\n')
            .scan(0, |pos, line| {
                let start = *pos;
                *pos += line.len() + 1;
                Some(start)
            })
            .collect();
        Self {
            source: source.into(),
            line_starts,
        }
    }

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
    /// Where to read files from instead of the workspace, so positions are
    /// computed against the same content that was checked, such as an
    /// editor's unsaved buffer
    database: Option<SourceDatabase>,
}

impl WorkspaceFiles {
    /// Create a new `WorkspaceFiles` instance.
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: RwLock::new(HashMap::with_capacity(1024)),
            database: None,
        }
    }

    /// Read files through `database`, so its overlays are what positions are
    /// computed against.
    #[must_use]
    pub fn with_database(database: SourceDatabase) -> Self {
        Self {
            cache: RwLock::new(HashMap::with_capacity(64)),
            database: Some(database),
        }
    }

    /// Use `sources` for these files, instead of what is in the workspace now
    ///
    /// # Panics
    /// Panics if the cache is poisoned
    #[must_use]
    pub fn with_sources(self, sources: &HashMap<WorkspacePath, String>) -> Self {
        self.cache
            .write()
            .expect("failed to lock workspace files cache")
            .extend(
                sources
                    .iter()
                    .map(|(path, source)| (path.clone(), WorkspaceFile::new(source.clone()))),
            );
        self
    }

    #[must_use]
    /// The content of a file, empty if it can't be read
    pub fn content(&self, path: &WorkspacePath) -> Rc<str> {
        self.get(path).source
    }

    #[must_use]
    /// The line of the file that contains the offset
    pub fn line_at(&self, path: &WorkspacePath, offset: usize) -> Option<String> {
        let source = self.get(path).source;
        let start = source.get(..offset)?.rfind('\n').map_or(0, |line| line + 1);
        source.get(start..)?.lines().next().map(str::to_string)
    }

    /// Get the file corresponding to the given id.
    fn get(&self, file_id: &WorkspacePath) -> WorkspaceFile {
        let mut cache = self
            .cache
            .write()
            .expect("failed to lock workspace files cache");
        cache
            .entry(file_id.clone())
            .or_insert_with(|| {
                WorkspaceFile::new(self.database.as_ref().map_or_else(
                    || file_id.read_to_string().unwrap_or_default(),
                    |database| {
                        database.source_for_path(file_id).map_or_else(
                            |_| String::new(),
                            |(_, snapshot)| snapshot.content().to_string(),
                        )
                    },
                ))
            })
            .clone()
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
