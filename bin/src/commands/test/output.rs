//! Progress output, in the style of `cargo nextest`

use std::{io::Write, time::Duration};

use hemtt_common::ansi::ansi_supported;

use super::runner::Status;

const GREEN: &str = "32";
const RED: &str = "31";
const YELLOW: &str = "33";

fn paint(color: &str, text: &str) -> String {
    if ansi_supported() {
        format!("\u{1b}[1;{color}m{text}\u{1b}[0m")
    } else {
        text.to_string()
    }
}

fn print(line: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn plural(count: usize, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

pub fn starting(tests: usize, files: usize) {
    print(&format!(
        "{} {} across {}",
        paint(GREEN, &format!("{:>12}", "Starting")),
        plural(tests, "test"),
        plural(files, "file"),
    ));
}

pub fn result(status: Status, duration: Duration, name: &str) {
    let (color, label) = match status {
        Status::Passed => (GREEN, "PASS"),
        Status::Failed => (RED, "FAIL"),
        Status::TimedOut => (YELLOW, "TIMEOUT"),
    };
    print(&format!(
        "{} [{:>8.3}s] {name}",
        paint(color, &format!("{label:>12}")),
        duration.as_secs_f64(),
    ));
}

pub fn passed(passed: usize, elapsed: Duration) {
    print(&format!(
        "{} [{:>8.3}s] {} passed",
        paint(GREEN, &format!("{:>12}", "Summary")),
        elapsed.as_secs_f64(),
        plural(passed, "test"),
    ));
}

pub fn failed(passed: usize, failed: usize, elapsed: Duration) {
    print(&format!(
        "{} [{:>8.3}s] {} run: {passed} passed, {failed} failed",
        paint(RED, &format!("{:>12}", "Summary")),
        elapsed.as_secs_f64(),
        plural(passed + failed, "test"),
    ));
}
