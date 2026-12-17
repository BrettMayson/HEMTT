pub mod bcte1_assertion_failed;
pub mod bcte2_script_error;
pub mod bcte3_timed_out;
pub mod bcte4_load_failed;
pub mod bcte5_arma_closed;
pub mod bcte6_tests_failed;
pub mod bcte7_no_tests;
pub mod bcte8_arma_unresponsive;

use hemtt_workspace::reporting::{Diagnostic, Label};

use super::locate::Location;

/// Attach a location to a diagnostic, as its primary label
fn with_location(diag: Diagnostic, location: Option<&Location>, message: &str) -> Diagnostic {
    match location {
        Some(location) => diag.with_label(
            Label::primary(location.path.clone(), location.span.clone()).with_message(message),
        ),
        None => diag,
    }
}
