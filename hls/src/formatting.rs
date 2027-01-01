//! Formatting of SQF and config files, with the same rules as `hemtt format`.

use hemtt_common::config::{FormatIndent, ProjectConfig};
use hemtt_format::{Indent, Language, format};
use tower_lsp::lsp_types::{
    DocumentFormattingParams, FormattingOptions, Position, Range, TextEdit,
};
use url::Url;

use crate::{
    files::FileCache,
    sqf::SqfAnalyzer,
    text,
    workspace::{EditorWorkspace, EditorWorkspaces},
};

/// The edits that format a file, `Err` is why it can't be
pub fn formatting(params: &DocumentFormattingParams) -> Result<Option<Vec<TextEdit>>, String> {
    let url = &params.text_document.uri;
    let Some(content) = FileCache::get().text(url) else {
        return Ok(None);
    };
    let Some(workspace) = EditorWorkspaces::get().guess_workspace(url) else {
        return Ok(None);
    };
    edits(&workspace, url, &content, &params.options)
}

fn edits(
    workspace: &EditorWorkspace,
    url: &Url,
    content: &str,
    editor: &FormattingOptions,
) -> Result<Option<Vec<TextEdit>>, String> {
    // Without a project there is no setting, the one of the editor is the best there is
    let indent = match workspace.config().as_deref().map(ProjectConfig::format) {
        Some(options) => {
            let excluded = url.to_file_path().is_ok_and(|path| {
                path.strip_prefix(workspace.root_disk())
                    .is_ok_and(|path| options.is_excluded(path))
            });
            if excluded {
                return Ok(None);
            }
            match options.indent() {
                FormatIndent::Spaces(size) => Indent::Spaces(size),
                FormatIndent::Tab => Indent::Tab,
            }
        }
        None if editor.insert_spaces => Indent::Spaces(editor.tab_size as usize),
        None => Indent::Tab,
    };
    let database = SqfAnalyzer::get()
        .get_database(workspace)
        .map_err(|e| e.to_string())?;
    let is_command = |name: &str| database.is_command_name(name);
    let filename = url.path().rsplit('/').next().unwrap_or_default();
    let Some(language) = Language::from_filename(filename, &is_command) else {
        return Ok(None);
    };
    let formatted = format(content, language, indent).map_err(|error| match error {
        hemtt_format::Error::Syntax { at, message } => {
            let line = text::position_at(content, at).line + 1;
            format!("This file can't be formatted, {message} (line {line})")
        }
        error @ hemtt_format::Error::Changed => {
            format!("This file can't be formatted, {error}")
        }
    })?;
    if formatted == content {
        return Ok(Some(Vec::new()));
    }
    Ok(Some(vec![TextEdit {
        range: Range::new(
            Position::new(0, 0),
            text::position_at(content, content.len()),
        ),
        new_text: formatted,
    }]))
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::{FormattingOptions, Position, Range, TextEdit};

    use super::edits;
    use crate::workspace::tests::fixture;

    fn run(project: &str, file: &str, content: &str) -> Result<Option<Vec<TextEdit>>, String> {
        let workspace = fixture(project);
        let url = workspace.url().join(file).expect("valid");
        let editor = FormattingOptions {
            tab_size: 2,
            insert_spaces: true,
            ..FormattingOptions::default()
        };
        edits(&workspace, &url, content, &editor)
    }

    #[test]
    fn formats() {
        let edits = run("project", "addons/a/a.sqf", "if(_a)then{\nhint \"é\"\n}")
            .expect("can be formatted")
            .expect("is supported");
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].new_text, "if (_a) then {\n    hint \"é\"\n}\n");
        assert_eq!(
            edits[0].range,
            Range::new(Position::new(0, 0), Position::new(2, 1))
        );
    }

    #[test]
    fn uses_the_editor_without_a_project() {
        let edits = run("plain", "a.hpp", "class A {\nb=1;\n};\n")
            .expect("can be formatted")
            .expect("is supported");
        assert_eq!(edits[0].new_text, "class A {\n  b = 1;\n};\n");
    }

    #[test]
    fn nothing_to_do() {
        assert_eq!(run("project", "a.sqf", "_a = 1;\n"), Ok(Some(Vec::new())));
        assert_eq!(run("project", "a.txt", "_a=1;"), Ok(None));
    }

    #[test]
    fn can_not_be_formatted() {
        let error = run("project", "a.sqf", "_a = 1;\n_b = \"a;\n").expect_err("does not end");
        assert!(error.contains("(line 2)"), "{error}");
    }
}
