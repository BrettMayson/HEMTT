//! Progress output, through the logger so it matches the rest of HEMTT's output
//! and is kept in `.hemttout/latest.log`

use std::time::Duration;

use dialoguer::console::style;

use super::runner::Status;

fn plural(count: usize, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

pub fn starting(tests: usize, files: usize) {
    info!(
        "Running {} from {}",
        plural(tests, "test"),
        plural(files, "file")
    );
}

pub fn result(status: Status, duration: Duration, name: &str) {
    let seconds = duration.as_secs_f64();
    // Print the result in the appropriate color
    match status {
        Status::Passed => println!("      {}    {seconds:>6.3}s {name}", style("PASS").green()),
        Status::Failed => println!("      {}    {seconds:>6.3}s {name}", style("FAIL").red()),
        Status::TimedOut => println!("      {} {seconds:>6.3}s {name}", style("TIMEOUT").yellow()),
    }
}

pub fn passed(passed: usize, elapsed: Duration) {
    info!(
        "{} passed in {:.3}s",
        plural(passed, "test"),
        elapsed.as_secs_f64()
    );
}

pub fn failed(passed: usize, failed: usize, elapsed: Duration) {
    error!(
        "{} failed, {passed} passed in {:.3}s",
        plural(failed, "test"),
        elapsed.as_secs_f64()
    );
}
