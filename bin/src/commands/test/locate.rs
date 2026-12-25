//! Map locations reported by Arma back to files in the project

use std::ops::Range;

use hemtt_common::arma::control::fromarma::StackFrame;
use hemtt_workspace::WorkspacePath;

use crate::context::Context;

/// The scope name the assertion functions set, see `hemtt_test.VR/init.sqf`
const SCOPE_ASSERT: &str = "hemtt_assert";
/// The scope name the test runner sets around each test
const SCOPE_TEST: &str = "hemtt_test";

#[derive(Debug, Clone)]
pub struct Location {
    pub path: WorkspacePath,
    pub span: Range<usize>,
}

/// Locate a file and line reported by Arma in the project
///
/// `snippet` is the statement Arma was executing, used to narrow the span
/// within the line when it can be found
pub fn locate(ctx: &Context, file: &str, line: u32, snippet: &str) -> Option<Location> {
    let path = project_file(ctx, file)?;
    let content = path.read_to_string().ok()?;
    let line = line_span(&content, line)?;
    let span = narrow(&content[line.clone()], snippet).map_or_else(
        || line.clone(),
        |r| line.start + r.start..line.start + r.end,
    );
    Some(Location { path, span })
}

/// Locate a test by its name, in the file that registered it
pub fn locate_test(path: &WorkspacePath, name: &str) -> Option<Location> {
    let content = path.read_to_string().ok()?;
    for quote in ['"', '\''] {
        let quoted = format!("{quote}{name}{quote}");
        if let Some(start) = content.find(&quoted) {
            return Some(Location {
                path: path.clone(),
                span: start..start + quoted.len(),
            });
        }
    }
    // the name may be built with a macro, point at the start of the file instead
    let end = content.find(['\r', '\n']).unwrap_or(content.len());
    Some(Location {
        path: path.clone(),
        span: 0..end,
    })
}

/// Choose the frames of a failed assertion's stack that are in the project
///
/// The first is where the assertion was called, the rest are its callers, up to the test.
pub fn failure_frames(ctx: &Context, stack: &[StackFrame]) -> Vec<Location> {
    let located = stack
        .iter()
        .map(|frame| locate(ctx, &frame.file, frame.line, &frame.snippet))
        .collect::<Vec<_>>();
    order_frames(stack, located)
}

/// Order located frames from the assertion outwards, see [`failure_frames`]
fn order_frames<T>(stack: &[StackFrame], located: Vec<Option<T>>) -> Vec<T> {
    let assert = stack
        .iter()
        .rposition(|f| f.scope.eq_ignore_ascii_case(SCOPE_ASSERT));
    let test = stack
        .iter()
        .position(|f| f.scope.eq_ignore_ascii_case(SCOPE_TEST));
    // Arma does not document the order of the stack, the scopes set by the
    // runner and the assertions show which end is which
    let innermost_first = match (assert, test) {
        (Some(assert), Some(test)) => assert < test,
        _ => false,
    };
    let (lower, upper) = match (assert, test) {
        (Some(assert), Some(test)) => (assert.min(test), assert.max(test)),
        (Some(assert), None) if innermost_first => (assert, located.len()),
        (Some(assert), None) => (0, assert),
        _ => (0, located.len()),
    };
    let mut frames = located
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i >= lower && *i <= upper)
        .filter_map(|(_, l)| l)
        .collect::<Vec<_>>();
    if !innermost_first {
        frames.reverse();
    }
    frames
}

/// Find a file reported by Arma in the project's addons
fn project_file(ctx: &Context, file: &str) -> Option<WorkspacePath> {
    // only in-game paths can be in the project, not paths on disk or in a mission
    if file.is_empty() || file.contains(':') || !file.contains('\\') {
        return None;
    }
    let file = if file.starts_with('\\') {
        file.to_string()
    } else {
        format!("\\{file}")
    };
    let located = ctx.workspace_path().locate(&file).ok()??.path;
    let in_addon = ctx.addons().iter().any(|addon| {
        located
            .as_str()
            .trim_start_matches('/')
            .starts_with(&format!("{}/", addon.folder()))
    });
    if in_addon && located.is_file().unwrap_or(false) {
        Some(located)
    } else {
        None
    }
}

/// The byte range of a 1-based line, without surrounding whitespace
fn line_span(content: &str, line: u32) -> Option<Range<usize>> {
    let index = (line.max(1) - 1) as usize;
    let mut start = 0;
    for (i, text) in content.split('\n').enumerate() {
        if i == index {
            let trimmed_start = text.len() - text.trim_start().len();
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return None;
            }
            let from = start + trimmed_start;
            return Some(from..from + trimmed.len());
        }
        start += text.len() + 1;
    }
    None
}

/// Find the statement within a line
fn narrow(line: &str, snippet: &str) -> Option<Range<usize>> {
    let statement = first_statement(snippet);
    if statement.is_empty() {
        return None;
    }
    line.find(statement)
        .map(|start| start..start + statement.len())
}

/// The first statement of a snippet, without its `;`
fn first_statement(snippet: &str) -> &str {
    let mut quote = None;
    for (i, c) in snippet.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, ';') => return snippet[..i].trim(),
            _ => {}
        }
    }
    snippet.trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(scope: &str) -> StackFrame {
        StackFrame {
            file: String::new(),
            line: 0,
            scope: scope.to_string(),
            snippet: String::new(),
        }
    }

    #[test]
    fn line_spans() {
        let content = "first\n  second line  \r\n\nfourth";
        assert_eq!(line_span(content, 1), Some(0..5));
        assert_eq!(
            &content[line_span(content, 2).expect("line 2")],
            "second line"
        );
        assert_eq!(line_span(content, 3), None);
        assert_eq!(&content[line_span(content, 4).expect("line 4")], "fourth");
        assert_eq!(line_span(content, 5), None);
    }

    #[test]
    fn statements() {
        assert_eq!(first_statement("[1, 2] call f; next"), "[1, 2] call f");
        assert_eq!(
            first_statement("[\"a;b\", 2] call f;"),
            "[\"a;b\", 2] call f"
        );
        assert_eq!(first_statement("  call f  "), "call f");
    }

    #[test]
    fn narrows() {
        let line = "if (true) then { [_a, 2] call hemtt_fnc_assertEq; };";
        let span = narrow(line, "[_a, 2] call hemtt_fnc_assertEq;").expect("found");
        assert_eq!(&line[span], "[_a, 2] call hemtt_fnc_assertEq");
        assert_eq!(narrow(line, "MACRO(1)"), None);
    }

    #[test]
    fn frames_outermost_first() {
        // runner, test, helper, assert, report
        let stack = [
            frame("hemtt_test"),
            frame(""),
            frame(""),
            frame("hemtt_assert"),
            frame(""),
        ];
        let located = vec![None, Some("test"), Some("helper"), None, None];
        assert_eq!(order_frames(&stack, located), vec!["helper", "test"]);
    }

    #[test]
    fn frames_innermost_first() {
        let stack = [
            frame(""),
            frame("HEMTT_ASSERT"),
            frame(""),
            frame(""),
            frame("hemtt_test"),
        ];
        let located = vec![None, None, Some("helper"), Some("test"), None];
        assert_eq!(order_frames(&stack, located), vec!["helper", "test"]);
    }

    #[test]
    fn frames_without_markers() {
        let stack = [frame(""), frame("")];
        let located = vec![Some("outer"), Some("inner")];
        assert_eq!(order_frames(&stack, located), vec!["inner", "outer"]);
    }
}
