//! Placeholders in the parameters passed to Arma 3

use std::path::Path;

use crate::controller::arma_path;

/// Replaced with the absolute path of the project root
pub const PROJECT_ROOT: &str = "{{HEMTT_PROJECT_ROOT}}";

/// The start of every placeholder, any other `{{` is left for the game
const PREFIX: &str = "{{HEMTT_";

/// Replace the placeholders in a launch parameter
///
/// # Errors
/// The first unknown placeholder
pub fn substitute(parameter: &str, root: &str) -> Result<String, String> {
    for (start, _) in parameter.match_indices(PREFIX) {
        let rest = &parameter[start..];
        if !rest.starts_with(PROJECT_ROOT) {
            let end = rest.find("}}").map_or(rest.len(), |end| end + 2);
            return Err(rest[..end].to_string());
        }
    }
    Ok(parameter.replace(PROJECT_ROOT, root))
}

/// The project root, as Arma sees it
pub fn project_root(folder: &Path) -> String {
    arma_path(Path::new(&without_verbatim(&folder.display().to_string())))
}

/// Remove the `\\?\` prefix of a Windows path, not every program can open those
fn without_verbatim(path: &str) -> String {
    path.strip_prefix(r"\\?\UNC\").map_or_else(
        || path.strip_prefix(r"\\?\").unwrap_or(path).to_string(),
        |share| format!(r"\\{share}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = r"C:\My Mods\test";

    #[test]
    fn project_root_is_replaced() {
        for (parameter, expected) in [
            (
                "-config={{HEMTT_PROJECT_ROOT}}/.hemtt/server.cfg",
                r"-config=C:\My Mods\test/.hemtt/server.cfg",
            ),
            ("{{HEMTT_PROJECT_ROOT}}", ROOT),
            (
                "-mod={{HEMTT_PROJECT_ROOT}};{{HEMTT_PROJECT_ROOT}}/b",
                r"-mod=C:\My Mods\test;C:\My Mods\test/b",
            ),
        ] {
            assert_eq!(substitute(parameter, ROOT), Ok(expected.to_string()));
        }
    }

    #[test]
    fn other_text_is_untouched() {
        for parameter in [
            "-world=empty",
            "",
            "-name={{REPOSITORY_ROOT}}",
            "-name={{hemtt_project_root}}",
            "-name={HEMTT_PROJECT_ROOT}",
            "-name=HEMTT_PROJECT_ROOT}}",
            "-init={{1,2},{3,4}}",
        ] {
            assert_eq!(substitute(parameter, ROOT), Ok(parameter.to_string()));
        }
    }

    #[test]
    fn unknown_placeholders_are_errors() {
        for (parameter, unknown) in [
            ("-config={{HEMTT_ROOT}}/a.cfg", "{{HEMTT_ROOT}}"),
            (
                "{{HEMTT_PROJECT_ROOT}}/{{HEMTT_NOPE}}/{{OTHER}}",
                "{{HEMTT_NOPE}}",
            ),
            ("-name={{HEMTT_é}}", "{{HEMTT_é}}"),
            // never closed
            ("-config={{HEMTT_PROJECT_ROOT}", "{{HEMTT_PROJECT_ROOT}"),
        ] {
            assert_eq!(substitute(parameter, ROOT), Err(unknown.to_string()));
        }
    }

    #[test]
    fn verbatim_prefix_is_removed() {
        for (path, expected) in [
            (r"\\?\C:\My Mods\test", r"C:\My Mods\test"),
            (r"\\?\UNC\server\share\test", r"\\server\share\test"),
            (r"C:\My Mods\test", r"C:\My Mods\test"),
            (r"\\server\share\test", r"\\server\share\test"),
        ] {
            assert_eq!(without_verbatim(path), expected);
        }
    }

    #[test]
    #[cfg(not(windows))]
    fn project_root_is_on_the_proton_drive() {
        assert_eq!(
            project_root(Path::new("/home/me/My Mods/test")),
            r"Z:\home\me\My Mods\test"
        );
    }

    #[test]
    #[cfg(windows)]
    fn project_root_is_a_plain_windows_path() {
        for path in [r"\\?\C:\My Mods\test", r"C:\My Mods\test"] {
            assert_eq!(project_root(Path::new(path)), r"C:\My Mods\test");
        }
    }
}
