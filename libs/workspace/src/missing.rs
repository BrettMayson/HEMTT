use hemtt_common::config::ProjectConfig;

use crate::reporting::Processed;

#[must_use]
/// Check if a target file is missing in the workspace
///
/// # Panics
/// Panics if there are no sources in the processed data
pub fn check_is_missing_file(target: &str, project: &ProjectConfig, processed: &Processed) -> bool {
    const ILLEGAL_CHARACTERS: &[char] = &['*', '?', '"', '<', '>', '|', ':', '%', ' '];
    if !target.contains('.') {
        return false;
    }
    if target.chars().any(|c| ILLEGAL_CHARACTERS.contains(&c)) {
        return false;
    }
    let target_lower = target.to_ascii_lowercase();
    if is_game_file(&target_lower) {
        return is_missing_game_file(target, processed);
    }
    let expected_paths = project.expected_paths();
    if !(expected_paths.iter().any(|p| target_lower.starts_with(p))) {
        return false;
    }
    if target.contains('/') {
        // always block targets containing '/' in path
        return true;
    }
    let workspace = processed
        .sources()
        .first()
        .map(|s| s.0.clone())
        .expect("no sources");
    if matches!(workspace.locate(target), Ok(Some(_))) {
        return false;
    }
    if !target.starts_with('\\') && matches!(workspace.locate(&format!(r"\{target}")), Ok(Some(_)))
    {
        return false;
    }
    true
}

#[must_use]
/// Is this the path of a file from the game?
pub fn is_game_file(target: &str) -> bool {
    target
        .trim_start_matches('\\')
        .get(..3)
        .is_some_and(|start| start.eq_ignore_ascii_case("a3\\"))
}

/// Only known when there is a P drive, which is only used with `pdrive = "require"`
fn is_missing_game_file(target: &str, processed: &Processed) -> bool {
    /// These are binarized, or are left out of the game
    const IGNORE: &[&str] = &["cpp", "hpp", "bin", "h", "inc"];
    let extension = target
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    if extension.is_none_or(|extension| IGNORE.contains(&extension.as_str())) {
        return false;
    }
    let Some((source, _)) = processed.sources().first() else {
        return false;
    };
    let Some(pdrive) = source.workspace().pdrive() else {
        return false;
    };
    if pdrive.contains(target) != Some(false) {
        return false;
    }
    // Files of the game can be in the `include` folder
    let absolute = format!("\\{}", target.trim_start_matches('\\'));
    !matches!(source.locate(&absolute), Ok(Some(_)))
}
