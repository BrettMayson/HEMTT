use std::{collections::HashMap, ops::Range, sync::Arc};

use tracing::warn;

use crate::{
    Error, SourceDatabase, WorkspacePath,
    position::{LineCol, Position},
    reporting::ExpansionMetadataStore,
};

use super::{
    BranchEdge, CharIndex, Code, Codes, Conditional, Directives, Output, Suppression, Token,
    definition::Definition, directives::without_comments,
};

pub type Sources = Vec<(WorkspacePath, String)>;

#[derive(Debug)]
/// A processed file
pub struct Processed {
    // Shared with every sub-region, a config can have a lot of them
    sources: Arc<Sources>,
    included_files: Arc<Vec<WorkspacePath>>,

    output: String,
    clean_output: String,
    clean_output_line_indexes: Vec<(usize, usize)>,
    clean_char_index: CharIndex,
    total_chars: usize,
    char_index: CharIndex,

    /// character offset for each line
    line_offsets: Arc<HashMap<WorkspacePath, HashMap<usize, usize>>>,

    /// string offset(start, stop), source, source position
    mappings: Vec<Mapping>,
    mappings_interval: intervaltree::IntervalTree<usize, usize>,

    macros: Arc<HashMap<String, Vec<(Position, Definition)>>>,

    #[allow(dead_code)]
    #[cfg(feature = "lsp")]
    /// Map of token definition to usage
    /// (definition, usages)
    usage: Arc<HashMap<Position, Vec<Position>>>,

    /// Warnings
    warnings: Codes,

    /// `__A3_DEBUG__` was used, so the output may differ when the game is started with `-debug`
    uses_debug_macro: bool,

    /// What the directives did, they are not in the output
    directives: Directives,

    /// Macro expansion metadata
    pub expansions: ExpansionMetadataStore,
}

#[derive(Default, Debug)]
struct Processing {
    sources: Sources,

    output: String,

    /// character offset for each line
    line_offsets: HashMap<WorkspacePath, HashMap<usize, usize>>,

    /// string offset(start, stop), source, source position
    mappings: Vec<Mapping>,

    directives: Directives,

    line: usize,
    col: usize,
    total_chars: usize,
}

fn append_token(
    processing: &mut Processing,
    string_stack: &mut Vec<char>,
    next_is_escape: &mut Option<Arc<Token>>,
    token: Arc<Token>,
    sources: &SourceDatabase,
) -> Result<(), Error> {
    if token.symbol().is_newline() && next_is_escape.is_some() {
        *next_is_escape = None;
        return Ok(());
    }
    if token.symbol().is_escape() {
        if *next_is_escape == Some(token.clone()) {
            *next_is_escape = None;
        } else if let Some(escape_token) = next_is_escape.clone() {
            *next_is_escape = None;
            append_token(
                processing,
                string_stack,
                next_is_escape,
                escape_token,
                sources,
            )?;
        } else {
            *next_is_escape = Some(token);
            return Ok(());
        }
    }
    if let Some(escape_token) = next_is_escape.clone() {
        append_token(
            processing,
            string_stack,
            next_is_escape,
            escape_token,
            sources,
        )?;
    }
    let path = token.position().path().clone();
    let source = processing
        .sources
        .iter()
        .position(|(s, _)| s == &path)
        .map_or_else(
            || {
                let content = sources.source_for_path(&path)?.1.content().to_string();
                processing.sources.push((path.clone(), content));
                Ok::<usize, Error>(processing.sources.len() - 1)
            },
            Ok,
        )?;
    if token.symbol().is_double_quote() {
        if string_stack.is_empty() {
            string_stack.push('"');
        } else if string_stack.last().expect("string stack is empty") == &'"' {
            string_stack.pop();
        } else {
            string_stack.push('"');
        }
    } else if token.symbol().is_single_quote() {
        if string_stack.is_empty() {
            string_stack.push('\'');
        } else if string_stack.last().expect("string stack is empty") == &'\''
            && token.position().start().0 != token.position().end().0
        {
            string_stack.pop();
        } else {
            string_stack.push('\'');
        }
    }
    if token.symbol().is_newline() {
        processing.line_offsets.entry(path).or_default().insert(
            token.position().end().line() - 1,
            token.position().end().offset(),
        );
        processing.output.push('\n');
        processing.mappings.push(Mapping {
            processed: (
                LineCol(processing.total_chars, (processing.line, processing.col)),
                {
                    processing.line += 1;
                    processing.col = 0;
                    processing.total_chars += 1;
                    LineCol(processing.total_chars, (processing.line, processing.col))
                },
            ),
            source,
            original: token.position().clone(),
            token,
            was_macro: false,
        });
    } else {
        let str = token.to_source();
        if str.is_empty() {
            return Ok(());
        }
        if str == "##" && string_stack.is_empty() {
            return Ok(());
        }
        processing.mappings.push(Mapping {
            processed: (
                LineCol(processing.total_chars, (processing.line, processing.col)),
                {
                    let chars = str.chars().count();
                    processing.col += chars;
                    processing.total_chars += chars;
                    processing.output.push_str(&str);
                    LineCol(
                        processing.total_chars + chars,
                        (processing.line, processing.col + chars),
                    )
                },
            ),
            source,
            original: token.position().clone(),
            token,
            was_macro: false,
        });
    }
    Ok(())
}

fn append_output(
    processing: &mut Processing,
    string_stack: &mut Vec<char>,
    next_is_escape: &mut Option<Arc<Token>>,
    output: Vec<Output>,
    sources: &SourceDatabase,
) -> Result<(), Error> {
    for o in output {
        match o {
            Output::Direct(t) => {
                append_token(processing, string_stack, next_is_escape, t, sources)?;
            }
            Output::Macro(root, o) => {
                let start = processing.total_chars;
                let line = processing.line;
                let col = processing.col;
                append_output(processing, string_stack, next_is_escape, o, sources)?;
                let end = processing.total_chars;
                let path = root.position().path().clone();
                let source = processing
                    .sources
                    .iter()
                    .position(|(s, _)| s.as_str() == path.as_str())
                    .unwrap_or_else(|| {
                        let content = sources
                            .source_for_path(&path)
                            .expect("file should exist if used")
                            .1
                            .content()
                            .to_string();
                        processing.sources.push((path, content));
                        processing.sources.len() - 1
                    });
                processing.mappings.push(Mapping {
                    processed: (
                        LineCol(start, (line, col)),
                        LineCol(end, (processing.line, processing.col)),
                    ),
                    source,
                    original: root.position().clone(),
                    token: root,
                    was_macro: true,
                });
            }
            Output::Branch(edge) => {
                let (BranchEdge::Start(id) | BranchEdge::End(id)) = edge;
                let output = &mut processing.directives.conditionals[id.conditional].branches
                    [id.branch]
                    .output;
                if let BranchEdge::Start(_) = edge {
                    output.start = processing.total_chars;
                }
                output.end = processing.total_chars;
            }
        }
    }
    Ok(())
}

pub fn clean_output(processed: &mut Processed) {
    let mut comitted_file = String::new();
    let mut comitted_line = 0;
    let lines = processed.output.lines();
    let mut output = String::new();
    let mut indexes = Vec::new();
    let mut cursor_offset = 0;
    let mut clean_cursor = 0;
    let mut pending_empty = 0;

    for line in lines {
        if line.trim().is_empty() {
            cursor_offset += line.chars().count() + 1;
            pending_empty += 1;
            continue;
        }

        let Some(map) = processed.mapping(cursor_offset + 1) else {
            panic!("mapping not found for offset {cursor_offset}");
        };

        let pending_line = comitted_line + pending_empty;
        let linenum = map.original().start().line();
        let file = map.original().path().as_virtual_str().replace('/', "\\");
        if file != comitted_file || pending_line != linenum {
            comitted_file = file;
            comitted_line = linenum;
            let line = format!("#line {linenum} \"{comitted_file}\"\n");
            output.push_str(&line);
            clean_cursor += line.chars().count();
            pending_empty = 0;
        }
        if pending_empty > 0 {
            for _ in 0..pending_empty {
                indexes.push((cursor_offset, clean_cursor));
                output.push('\n');
                clean_cursor += 1;
            }
            comitted_line += pending_empty;
            pending_empty = 0;
        }
        indexes.push((cursor_offset, clean_cursor));
        output.push_str(line);
        output.push('\n');
        let chars = line.chars().count() + 1;
        cursor_offset += chars;
        clean_cursor += chars;
        comitted_line += 1;
    }
    processed.clean_char_index = CharIndex::new(&output);
    processed.clean_output = output;
    processed.clean_output_line_indexes = indexes;
}

impl Processed {
    /// Process the output of the preprocessor
    ///
    /// # Errors
    /// [`Error::Workspace`] if a workspace path could not be read
    pub fn new(
        output: Vec<Output>,
        macros: HashMap<String, Vec<(Position, Definition)>>,
        included_files: Vec<WorkspacePath>,
        sources: &SourceDatabase,
        #[cfg(feature = "lsp")] usage: HashMap<Position, Vec<Position>>,
        warnings: Codes,
        directives: Directives,
    ) -> Result<Self, Error> {
        let mut processing = Processing {
            directives,
            ..Processing::default()
        };
        let mut string_stack = Vec::new();
        let mut next_is_escape = None;
        append_output(
            &mut processing,
            &mut string_stack,
            &mut next_is_escape,
            output,
            sources,
        )?;

        let mut processed = Self {
            sources: Arc::new(processing.sources),
            included_files: Arc::new(included_files),
            char_index: CharIndex::new(&processing.output),
            directives: processing.directives,
            output: processing.output,
            clean_output: String::new(),
            clean_output_line_indexes: Vec::new(),
            clean_char_index: CharIndex::default(),
            line_offsets: Arc::new(processing.line_offsets),
            mappings_interval: processing
                .mappings
                .iter()
                .enumerate()
                .map(|(idx, map)| {
                    (
                        map.processed_start().offset()..map.processed_end().offset(),
                        idx,
                    )
                })
                .collect(),
            mappings: processing.mappings,
            total_chars: processing.total_chars,
            macros: Arc::new(macros),
            #[cfg(feature = "lsp")]
            usage: Arc::new(usage),
            warnings,
            uses_debug_macro: false,
            expansions: ExpansionMetadataStore::new(),
        };

        clean_output(&mut processed);
        Ok(processed)
    }

    #[must_use]
    /// Get the output suitable for further processing
    /// Ignores certain tokens
    pub fn as_str(&self) -> &str {
        &self.output
    }

    #[must_use]
    /// Get the included files
    pub fn included_files(&self) -> &Vec<WorkspacePath> {
        &self.included_files
    }

    #[must_use]
    // Get the length of the output in characters
    pub const fn output_chars(&self) -> usize {
        self.total_chars
    }

    #[must_use]
    /// Character offset for a line
    pub fn line_offset(&self, source: &WorkspacePath, line: usize) -> Option<usize> {
        self.line_offsets.get(source)?.get(&line).copied()
    }

    #[must_use]
    /// Get the files used in preprocessing
    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    #[must_use]
    /// Get a source by index
    ///
    /// Returns `Some((path, content))` if the index is in bounds
    /// Returns `None` if the index is out of bounds
    pub fn source(&self, index: usize) -> Option<&(WorkspacePath, String)> {
        self.sources.get(index)
    }

    #[must_use]
    /// The file that was preprocessed, and not one of those it includes
    ///
    /// `None` if nothing in the output is from that file
    pub fn entry(&self) -> Option<&(WorkspacePath, String)> {
        self.sources
            .iter()
            .find(|(path, _)| !self.included_files.contains(path))
    }

    #[must_use]
    /// Get the sources for arianne
    pub fn sources_adrianne(&self) -> Vec<(String, String)> {
        self.sources
            .iter()
            .map(|(path, content)| (path.to_string(), content.clone()))
            .collect()
    }

    #[must_use]
    /// Get the tree mapping at a position in the stringified output
    pub fn mappings(&self, offset: usize) -> Vec<&Mapping> {
        let mut mappings = self
            .mappings_interval
            .query_point(offset)
            .collect::<Vec<_>>();
        mappings.sort_by_key(|item| item.value);
        mappings
            .iter()
            .map(|item| &self.mappings[item.value])
            .collect()
    }

    #[must_use]
    /// Get the deepest tree mapping at a position in the stringified output
    pub fn mapping(&self, offset: usize) -> Option<&Mapping> {
        self.mappings_interval
            .query_point(offset)
            .max_by_key(|item| item.value)
            .map(|item| &self.mappings[item.value])
    }

    #[must_use]
    /// Get the deepest tree mapping at a position in the stringified output
    pub fn mapping_no_macros(&self, offset: usize) -> Option<&Mapping> {
        self.mappings(offset)
            .into_iter()
            .rev()
            .find(|m| !m.was_macro)
    }

    #[must_use]
    /// Converts offsets in the output between bytes and characters, spans are in characters
    pub const fn char_index(&self) -> &CharIndex {
        &self.char_index
    }

    #[must_use]
    /// Every `#if`, `#ifdef` and `#ifndef` that decided what is in the output
    pub fn conditionals(&self) -> &[Conditional] {
        &self.directives.conditionals
    }

    #[must_use]
    /// The parts of files where lints are suppressed by a `#pragma`
    pub fn suppressions(&self) -> &[Suppression] {
        &self.directives.suppressions
    }

    #[must_use]
    /// Variables from `#pragma hemtt ignore_variables`
    pub fn ignored_variables(&self) -> &[String] {
        &self.directives.ignored_variables
    }

    #[must_use]
    /// If the code at an offset is in the output whenever the code at `other` is
    ///
    /// It isn't when it is in an `#ifdef` that `other` is not in, with other macros it would have
    /// been left out.
    pub fn is_there_with(&self, offset: usize, other: usize) -> bool {
        self.conditionals()
            .iter()
            .flat_map(|conditional| &conditional.branches)
            .all(|branch| !branch.output.contains(&offset) || branch.output.contains(&other))
    }

    /// The code that conditional directives left out between two offsets in the output
    ///
    /// With other macros defined it would have been there. Code that was left out right before or
    /// after the span is included.
    pub fn left_out(&self, span: Range<usize>) -> impl Iterator<Item = &str> {
        self.conditionals()
            .iter()
            .flat_map(|conditional| &conditional.branches)
            .filter(move |branch| {
                !branch.active && span.start <= branch.output.start && branch.output.end <= span.end
            })
            .filter_map(|branch| {
                let file = branch.directive.position().path();
                let (_, source) = self.sources.iter().find(|(path, _)| path == file)?;
                source.get(branch.body.clone()?)
            })
    }

    #[must_use]
    /// If code that was left out between two offsets has one of the words, in any case
    pub fn left_out_has(&self, span: Range<usize>, words: &[&str]) -> bool {
        self.left_out(span).any(|code| {
            without_comments(code)
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|word| words.iter().any(|w| w.eq_ignore_ascii_case(word)))
        })
    }

    #[must_use]
    /// Where the innermost branch of a conditional directive that an offset is in ends
    pub fn branch_end(&self, offset: usize) -> Option<usize> {
        self.conditionals()
            .iter()
            .flat_map(|conditional| &conditional.branches)
            .filter(|branch| branch.output.contains(&offset))
            .map(|branch| branch.output.end)
            .min()
    }

    #[must_use]
    /// If there is a directive in a part of a file, in bytes
    pub fn has_directive(&self, file: &WorkspacePath, range: &Range<usize>) -> bool {
        self.directives.all.iter().any(|directive| {
            let position = directive.position();
            range.contains(&position.start().offset()) && position.path() == file
        })
    }

    /// Where each use of a macro is in the output, macros in a macro are before it
    pub fn macro_ranges(&self) -> impl Iterator<Item = (Range<usize>, &Arc<Token>)> {
        self.mappings
            .iter()
            .filter(|mapping| mapping.was_macro)
            .map(|mapping| {
                let (start, end) = mapping.processed;
                (start.offset()..end.offset(), &mapping.token)
            })
    }

    #[must_use]
    /// Get the macros defined
    pub fn macros(&self) -> &HashMap<String, Vec<(Position, Definition)>> {
        &self.macros
    }

    #[must_use]
    /// Returns the warnings
    pub fn warnings(&self) -> &[Arc<dyn Code>] {
        &self.warnings
    }

    #[must_use]
    /// Returns whether the file should not be rapified
    pub const fn no_rapify(&self) -> bool {
        self.directives.no_rapify
    }

    #[must_use]
    /// Returns whether `__A3_DEBUG__` was used, so the output may differ
    /// when the game is started with `-debug`
    pub const fn uses_debug_macro(&self) -> bool {
        self.uses_debug_macro
    }

    /// Set whether `__A3_DEBUG__` was used, by the preprocessor
    pub const fn set_uses_debug_macro(&mut self, value: bool) {
        self.uses_debug_macro = value;
    }

    #[must_use]
    /// Return a string with the source from the span
    pub fn extract(&self, span: &Range<usize>) -> Arc<str> {
        if span.start == span.end {
            warn!("tried to extract an invalid span");
            return Arc::from("");
        }
        let bytes = self.char_index.to_bytes(span.clone());
        let end = bytes.end.min(self.output.len());
        Arc::from(&self.output[bytes.start.min(end)..end])
    }

    #[must_use]
    /// The lines of the output that a span is on
    pub fn lines_of(&self, span: &Range<usize>) -> &str {
        let bytes = self.char_index.to_bytes(span.clone());
        let start = bytes.start.min(self.output.len());
        let end = bytes.end.clamp(start, self.output.len());
        let start = self.output[..start].rfind('\n').map_or(0, |line| line + 1);
        let end = self.output[end..]
            .find('\n')
            .map_or(self.output.len(), |line| end + line);
        &self.output[start..end]
    }

    #[must_use]
    /// Return the entire clean output
    pub fn clean_output(&self) -> &str {
        &self.clean_output
    }

    #[must_use]
    /// Create a [`Processed`] for text that is in a part of the output, like the code in a string
    ///
    /// `boundaries` has the offset in `new_output` for each character of `from_span`, and for the
    /// end of it. All offsets are in characters.
    ///
    /// # Panics
    /// If `boundaries` is not for `from_span`
    pub fn select_sub_region(
        &self,
        new_output: String,
        boundaries: &[usize],
        from_span: &Range<usize>,
        ignore_variables: &[&str],
    ) -> Self {
        assert_eq!(
            boundaries.len(),
            from_span.len() + 1,
            "there must be a boundary for every character, and for the end"
        );
        let total_chars = new_output.chars().count();
        let translate = |range: &Range<usize>| {
            if range.start >= from_span.end || range.end <= from_span.start {
                return None;
            }
            let start = boundaries[range.start.max(from_span.start) - from_span.start];
            let end = if range.end >= from_span.end {
                // what is at the end of the region is also what is right after the new output,
                // that is where the parser reports an unexpected end
                total_chars + 1
            } else {
                boundaries[range.end - from_span.start]
            };
            (start < end).then_some(start..end)
        };

        // where each line of the new output starts
        let lines: Vec<usize> = std::iter::once(0)
            .chain(
                new_output
                    .chars()
                    .enumerate()
                    .filter(|(_, c)| *c == '\n')
                    .map(|(offset, _)| offset + 1),
            )
            .collect();
        let line_col = |offset: usize| {
            let line = lines.partition_point(|start| *start <= offset);
            LineCol(offset, (line, offset - lines[line - 1] + 1))
        };

        let mappings: Vec<Mapping> = self
            .mappings
            .iter()
            .filter_map(|m| {
                let range = translate(&(m.processed_start().offset()..m.processed_end().offset()))?;
                Some(Mapping {
                    source: m.source,
                    processed: (line_col(range.start), line_col(range.end)),
                    original: m.original.clone(),
                    token: m.token.clone(),
                    was_macro: m.was_macro,
                })
            })
            .collect();

        let mappings_interval = mappings
            .iter()
            .enumerate()
            .map(|(idx, map)| {
                (
                    map.processed_start().offset()..map.processed_end().offset(),
                    idx,
                )
            })
            .collect();

        let mut expansions = ExpansionMetadataStore::new();
        for (range, metadata) in self.expansions.iter() {
            if let Some(range) = translate(range) {
                expansions.register(range, metadata.clone());
            }
        }
        expansions.build_interval_tree();

        let mut directives = self.directives.clone();
        // where the branches are in the output is not the same in the sub-region
        directives.conditionals.clear();
        directives
            .ignored_variables
            .extend(ignore_variables.iter().map(ToString::to_string));

        let mut processed = Self {
            sources: self.sources.clone(),
            included_files: self.included_files.clone(),
            char_index: CharIndex::new(&new_output),
            output: new_output,
            clean_output: String::new(),
            clean_output_line_indexes: Vec::new(),
            clean_char_index: CharIndex::default(),
            total_chars,
            line_offsets: self.line_offsets.clone(),
            mappings_interval,
            mappings,
            macros: self.macros.clone(),
            #[cfg(feature = "lsp")]
            usage: self.usage.clone(),
            // they are already reported for the whole file
            warnings: Vec::new(),
            uses_debug_macro: self.uses_debug_macro,
            directives,
            expansions,
        };

        clean_output(&mut processed);
        processed
    }

    #[must_use]
    /// Return a string with the source from the span
    pub fn clean_span(&self, span: &Range<usize>) -> Range<usize> {
        fn find_point(processed: &Processed, target: usize) -> usize {
            let idx = processed
                .clean_output_line_indexes
                .binary_search_by(|(original, _)| original.cmp(&target))
                .unwrap_or_else(|i| i.saturating_sub(1));
            let last_start = processed
                .clean_output_line_indexes
                .get(idx)
                .copied()
                .unwrap_or((0, 0));
            let chars = last_start.1 - 1 + (target - last_start.0);
            processed
                .clean_char_index
                .to_byte(chars)
                .min(processed.clean_output.len())
                + 1
        }
        let start = find_point(self, span.start);
        let end = find_point(self, span.end);
        start..end
    }

    #[cfg(feature = "lsp")]
    #[must_use]
    pub fn usage(&self) -> &HashMap<Position, Vec<Position>> {
        &self.usage
    }

    #[cfg(feature = "lsp")]
    #[must_use]
    pub fn cache(self) -> CacheProcessed {
        CacheProcessed {
            output: self.clean_output,
            macros: Arc::unwrap_or_clone(self.macros),
            usage: Arc::unwrap_or_clone(self.usage),
        }
    }
}

pub struct CacheProcessed {
    pub output: String,
    pub macros: HashMap<String, Vec<(Position, Definition)>>,
    pub usage: HashMap<Position, Vec<Position>>,
}

#[derive(Clone, Debug)]
/// A mapping from the stringified output to the original source
pub struct Mapping {
    source: usize,
    processed: (LineCol, LineCol),
    original: Position,
    token: Arc<Token>,
    was_macro: bool,
}

impl Mapping {
    #[must_use]
    /// Get the source of the processed token
    pub const fn source(&self) -> usize {
        self.source
    }

    #[must_use]
    /// Get the start of the processed token
    pub const fn processed_start(&self) -> LineCol {
        self.processed.0
    }

    #[must_use]
    /// Get the end of the processed token
    pub const fn processed_end(&self) -> LineCol {
        self.processed.1
    }

    #[must_use]
    /// Get the start column of the original token
    pub const fn original_start(&self) -> usize {
        self.original.start().0
    }

    #[must_use]
    /// Get the end column of the original token
    pub const fn original_end(&self) -> usize {
        self.original.end().0
    }

    #[must_use]
    /// Get the original position
    pub const fn original(&self) -> &Position {
        &self.original
    }

    #[must_use]
    /// Get the original token
    pub const fn token(&self) -> &Arc<Token> {
        &self.token
    }

    #[must_use]
    /// Get whether the token came from a macro
    pub const fn was_macro(&self) -> bool {
        self.was_macro
    }
}
