//! Quick fixes: applying a lint's suggestion to the code it flags.

use std::collections::HashMap;

use tower_lsp::lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, CodeActionParams, Diagnostic, TextEdit,
    WorkspaceEdit,
};
use url::Url;

use crate::{files::FileCache, lint::Fix, text};

pub fn code_actions(params: &CodeActionParams) -> Vec<CodeActionOrCommand> {
    let url = &params.text_document.uri;
    let Some(text) = FileCache::get().text(url) else {
        return Vec::new();
    };
    params
        .context
        .diagnostics
        .iter()
        .filter_map(|diagnostic| quick_fix(url, &text, diagnostic))
        .map(CodeActionOrCommand::CodeAction)
        .collect()
}

fn quick_fix(url: &Url, text: &str, diagnostic: &Diagnostic) -> Option<CodeAction> {
    let fix: Fix = serde_json::from_value(diagnostic.data.clone()?).ok()?;
    // the code has changed since it was checked, the fix no longer fits it
    let start = text::offset_at(text, fix.range.start);
    let end = text::offset_at(text, fix.range.end);
    if text.get(start..end)? != fix.original {
        return None;
    }
    Some(CodeAction {
        title: title(&fix.replacement),
        kind: Some(CodeActionKind::QUICKFIX),
        diagnostics: Some(vec![diagnostic.clone()]),
        edit: Some(WorkspaceEdit {
            changes: Some(HashMap::from([(
                url.clone(),
                vec![TextEdit {
                    range: fix.range,
                    new_text: fix.replacement,
                }],
            )])),
            ..WorkspaceEdit::default()
        }),
        is_preferred: Some(true),
        ..CodeAction::default()
    })
}

/// The action's title, naming the replacement on one line and cut short.
fn title(replacement: &str) -> String {
    let flat = replacement.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = if flat.chars().count() > 50 {
        format!("{}…", flat.chars().take(49).collect::<String>())
    } else {
        flat
    };
    format!("Replace with `{shown}`")
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::{Diagnostic, Position, Range};
    use url::Url;

    use super::{quick_fix, title};
    use crate::lint::Fix;

    fn diagnostic(start: u32, end: u32, original: &str, replacement: &str) -> Diagnostic {
        let range = Range::new(Position::new(0, start), Position::new(0, end));
        Diagnostic {
            range,
            data: serde_json::to_value(Fix {
                range,
                replacement: replacement.to_string(),
                original: original.to_string(),
            })
            .ok(),
            ..Diagnostic::default()
        }
    }

    #[test]
    fn replaces_flagged_code() {
        let url = Url::parse("file:///fix/a.sqf").expect("url");
        let text = "_x = getPos Player;";
        let action = quick_fix(&url, text, &diagnostic(12, 18, "Player", "player")).expect("a fix");
        assert_eq!(action.title, "Replace with `player`");
        let edits = &action.edit.expect("edit").changes.expect("changes")[&url];
        assert_eq!(edits[0].new_text, "player");
    }

    /// The diagnostic is from before the last edit; its fix must not apply
    /// to whatever now sits in its range.
    #[test]
    fn stale_fixes_are_not_offered() {
        let url = Url::parse("file:///fix/a.sqf").expect("url");
        let text = "_x = getPos _unit;";
        assert!(quick_fix(&url, text, &diagnostic(12, 17, "Player", "player")).is_none());
    }

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(title("a\n  b"), "Replace with `a b`");
        assert!(title(&"x".repeat(80)).chars().count() < 70);
    }
}
