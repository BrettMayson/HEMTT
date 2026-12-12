use arma_rs::{CallContextStackTrace, Context, Group};
use hemtt_common::arma::control::fromarma::{Failure, Message, ScriptError, StackFrame, Test};

use crate::send;

/// The longest snippet sent to HEMTT, in bytes
const SNIPPET_MAX: usize = 300;

pub fn group() -> Group {
    Group::new()
        .command("alive", |ctx: Context| {
            send(&ctx, Message::Test(Test::Alive));
        })
        .command("ready", |ctx: Context| {
            send(&ctx, Message::Test(Test::Ready));
        })
        .command(
            "loaded",
            |ctx: Context, file: String, tests: Vec<String>| {
                send(&ctx, Message::Test(Test::Loaded { file, tests }));
            },
        )
        .command(
            "load_failed",
            |ctx: Context, file: String, error: String| {
                send(&ctx, Message::Test(Test::LoadFailed { file, error }));
            },
        )
        .command(
            "started",
            |ctx: Context, file: String, name: String, timeout: f64| {
                send(
                    &ctx,
                    Message::Test(Test::Started {
                        file,
                        name,
                        timeout,
                    }),
                );
            },
        )
        .command("fail", fail)
        .command("script_error", script_error)
        .command(
            "finished",
            |ctx: Context, file: String, name: String, timed_out: bool| {
                send(
                    &ctx,
                    Message::Test(Test::Finished {
                        file,
                        name,
                        timed_out,
                    }),
                );
            },
        )
}

/// An assertion failed
///
/// `left` and `right` are the values formatted with `str`, so a string value is
/// always quoted, an empty string means the assertion has no such value
#[allow(clippy::needless_pass_by_value)]
fn fail(
    ctx: Context,
    call: CallContextStackTrace,
    kind: String,
    message: String,
    left: String,
    right: String,
) {
    let stack = call
        .stack_trace()
        .lines
        .iter()
        .map(|line| StackFrame {
            file: line.source_file.clone(),
            line: line.line_number,
            scope: line.scope_name.clone(),
            snippet: snippet(&line.file_content, line.file_offset as usize),
        })
        .collect();
    send(
        &ctx,
        Message::Test(Test::Failure(Failure {
            kind,
            message,
            left: Some(left).filter(|s| !s.is_empty()),
            right: Some(right).filter(|s| !s.is_empty()),
            stack,
        })),
    );
}

#[allow(clippy::needless_pass_by_value)]
fn script_error(ctx: Context, message: String, file: String, line: u32, snippet: String) {
    send(
        &ctx,
        Message::Test(Test::ScriptError(ScriptError {
            message,
            file,
            line,
            snippet: truncate(snippet.trim()),
        })),
    );
}

/// The statement at `offset`, up to the end of its line
fn snippet(content: &str, offset: usize) -> String {
    let Some(rest) = content.as_bytes().get(offset..) else {
        return String::new();
    };
    let end = rest
        .iter()
        .position(|b| *b == b'\n' || *b == b'\r')
        .unwrap_or(rest.len());
    truncate(String::from_utf8_lossy(&rest[..end]).trim())
}

fn truncate(text: &str) -> String {
    if text.len() <= SNIPPET_MAX {
        return text.to_string();
    }
    let mut end = SNIPPET_MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::{snippet, truncate};

    #[test]
    fn snippet_to_end_of_line() {
        let content = "private _a = 1;\n    [_a, 2] call hemtt_fnc_assertEq;\r\nnext";
        assert_eq!(snippet(content, 20), "[_a, 2] call hemtt_fnc_assertEq;");
    }

    #[test]
    fn snippet_out_of_range() {
        assert_eq!(snippet("abc", 10), "");
        assert_eq!(snippet("abc", 3), "");
    }

    #[test]
    fn truncate_on_char_boundary() {
        let text = "é".repeat(200);
        let out = truncate(&text);
        assert!(out.len() <= super::SNIPPET_MAX);
        assert!(out.chars().all(|c| c == 'é'));
    }
}
