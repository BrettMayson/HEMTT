use std::collections::HashMap;

use tower_lsp::{
    jsonrpc,
    lsp_types::{
        DocumentHighlight, Location, Position, PrepareRenameResponse, TextEdit, WorkspaceEdit,
    },
};
use url::Url;

use crate::{
    files::FileCache,
    lexer::Language,
    text::{self, LineIndex},
};

use super::locals;

fn sqf_text(url: &Url) -> Option<String> {
    if Language::from_url(url)? != Language::Sqf {
        return None;
    }
    FileCache::get().text(url)
}

/// Every occurrence of the private variable under the cursor, marked as
/// read or written.
pub fn document_highlight(url: &Url, position: Position) -> Option<Vec<DocumentHighlight>> {
    let text = sqf_text(url)?;
    let (name, _) = locals::name_at(&text, text::offset_at(&text, position))?;
    let index = LineIndex::new(&text);
    Some(
        locals::occurrences(&text, &name)
            .into_iter()
            .map(|o| DocumentHighlight {
                range: index.range(&o.span),
                kind: Some(o.kind),
            })
            .collect(),
    )
}

/// Every occurrence of the private variable under the cursor. A private
/// variable can't be seen from another file, so this never leaves the file.
pub fn references(
    url: &Url,
    position: Position,
    include_declaration: bool,
) -> Option<Vec<Location>> {
    let text = sqf_text(url)?;
    let (name, _) = locals::name_at(&text, text::offset_at(&text, position))?;
    let declaration = locals::definition(&text, &name);
    let index = LineIndex::new(&text);
    Some(
        locals::occurrences(&text, &name)
            .into_iter()
            .filter(|o| include_declaration || Some(&o.span) != declaration.as_ref())
            .map(|o| Location {
                uri: url.clone(),
                range: index.range(&o.span),
            })
            .collect(),
    )
}

/// Only a private variable the script declares itself can be renamed.
pub fn prepare_rename(
    url: &Url,
    position: Position,
) -> jsonrpc::Result<Option<PrepareRenameResponse>> {
    let Some(text) = sqf_text(url) else {
        return Ok(None);
    };
    let Some((name, span)) = locals::name_at(&text, text::offset_at(&text, position)) else {
        return Ok(None);
    };
    if locals::is_magic(&name) {
        return Err(invalid(format!(
            "`{name}` is set by the engine and can't be renamed"
        )));
    }
    Ok(Some(PrepareRenameResponse::RangeWithPlaceholder {
        range: text::range_at(&text, &span),
        placeholder: text[span].to_string(),
    }))
}

pub fn rename(
    url: &Url,
    position: Position,
    new_name: &str,
) -> jsonrpc::Result<Option<WorkspaceEdit>> {
    let Some(text) = sqf_text(url) else {
        return Ok(None);
    };
    let Some((name, _)) = locals::name_at(&text, text::offset_at(&text, position)) else {
        return Ok(None);
    };
    if locals::is_magic(&name) {
        return Err(invalid(format!(
            "`{name}` is set by the engine and can't be renamed"
        )));
    }
    // a private variable must stay private, or it becomes a global
    let new_name = if new_name.starts_with('_') {
        new_name.to_string()
    } else {
        format!("_{new_name}")
    };
    if !locals::is_private_name(&new_name) {
        return Err(invalid(format!(
            "`{new_name}` is not a valid variable name"
        )));
    }
    if locals::is_magic(&new_name) {
        return Err(invalid(format!("`{new_name}` is set by the engine")));
    }
    if !new_name.eq_ignore_ascii_case(&name) && !locals::occurrences(&text, &new_name).is_empty() {
        return Err(invalid(format!(
            "`{new_name}` is already used in this file"
        )));
    }
    let index = LineIndex::new(&text);
    let edits = locals::occurrences(&text, &name)
        .into_iter()
        .map(|o| TextEdit {
            range: index.range(&o.span),
            new_text: new_name.clone(),
        })
        .collect();
    Ok(Some(WorkspaceEdit {
        changes: Some(HashMap::from([(url.clone(), edits)])),
        ..WorkspaceEdit::default()
    }))
}

fn invalid(message: String) -> jsonrpc::Error {
    jsonrpc::Error::invalid_params(message)
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::Position;
    use url::Url;

    use super::{prepare_rename, rename};
    use crate::{TextDocumentItem, TextInformation, files::FileCache};

    fn open(name: &str, text: &str) -> Url {
        let url = Url::parse(&format!("file:///rename-tests/{name}.sqf")).expect("url");
        FileCache::get().on_change(&TextDocumentItem {
            uri: url.clone(),
            text: TextInformation::Full(text),
            version: Some(1),
        });
        url
    }

    #[test]
    fn renames_every_occurrence() {
        let url = open("every", "params [\"_a\"];\n_a = _A + 1;");
        let edit = rename(&url, Position::new(1, 0), "b")
            .expect("ok")
            .expect("edit");
        let edits = &edit.changes.expect("changes")[&url];
        assert_eq!(edits.len(), 3);
        assert!(edits.iter().all(|e| e.new_text == "_b"));
    }

    #[test]
    fn refuses_collisions_and_magic_variables() {
        let url = open("refuse", "_a = 1; _b = 2; { _x } forEach [];");
        assert!(rename(&url, Position::new(0, 0), "_b").is_err());
        assert!(rename(&url, Position::new(0, 0), "_this").is_err());
        assert!(rename(&url, Position::new(0, 0), "_bad name").is_err());
        assert!(prepare_rename(&url, Position::new(0, 19)).is_err());
        // renaming to a different case of the same name is fine
        assert!(rename(&url, Position::new(0, 0), "_A").is_ok());
    }
}
