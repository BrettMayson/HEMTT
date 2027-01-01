use std::path::Path;

use glob::Pattern;
use serde::{Deserialize, Deserializer, Serialize};

#[allow(clippy::module_name_repetitions)]
#[derive(PartialEq, Eq, Debug, Default, Clone)]
/// Options for `hemtt format`
pub struct FormatOptions {
    indent: FormatIndent,
    exclude: Vec<Pattern>,
}

impl FormatOptions {
    #[must_use]
    /// What lines are indented with
    pub const fn indent(&self) -> FormatIndent {
        self.indent
    }

    #[must_use]
    /// If a file should not be formatted, the path is relative to the project
    pub fn is_excluded(&self, path: &Path) -> bool {
        self.exclude
            .iter()
            .any(|pattern| pattern.matches_path(path))
    }
}

#[derive(PartialEq, Eq, Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "FormatIndentFile", into = "FormatIndentFile")]
pub enum FormatIndent {
    Spaces(usize),
    Tab,
}

impl Default for FormatIndent {
    fn default() -> Self {
        Self::Spaces(4)
    }
}

#[derive(PartialEq, Eq, Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum FormatIndentFile {
    Spaces(usize),
    Name(String),
}

impl TryFrom<FormatIndentFile> for FormatIndent {
    type Error = String;

    fn try_from(file: FormatIndentFile) -> Result<Self, Self::Error> {
        match file {
            FormatIndentFile::Spaces(size @ 1..=16) => Ok(Self::Spaces(size)),
            FormatIndentFile::Name(name) if name == "tab" => Ok(Self::Tab),
            _ => Err("`indent` must be \"tab\" or a number of spaces from 1 to 16".to_string()),
        }
    }
}

impl From<FormatIndent> for FormatIndentFile {
    fn from(indent: FormatIndent) -> Self {
        match indent {
            FormatIndent::Spaces(size) => Self::Spaces(size),
            FormatIndent::Tab => Self::Name("tab".to_string()),
        }
    }
}

#[allow(clippy::module_name_repetitions)]
#[derive(PartialEq, Eq, Debug, Default, Clone, Serialize, Deserialize)]
pub struct FormatSectionFile {
    #[serde(default)]
    indent: FormatIndent,
    #[serde(default, deserialize_with = "patterns")]
    exclude: Vec<String>,
}

/// Report a pattern that is not valid while the file is read
fn patterns<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let patterns = Vec::<String>::deserialize(deserializer)?;
    for pattern in &patterns {
        Pattern::new(pattern).map_err(|error| {
            serde::de::Error::custom(format!("`{pattern}` is not a valid pattern: {error}"))
        })?;
    }
    Ok(patterns)
}

impl From<FormatSectionFile> for FormatOptions {
    fn from(file: FormatSectionFile) -> Self {
        Self {
            indent: file.indent,
            exclude: file
                .exclude
                .iter()
                .filter_map(|pattern| Pattern::new(pattern).ok())
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{FormatIndent, FormatOptions, FormatSectionFile};

    fn options(toml: &str) -> Result<FormatOptions, toml::de::Error> {
        toml::from_str::<FormatSectionFile>(toml).map(Into::into)
    }

    #[test]
    fn default() {
        let options = options("").expect("valid");
        assert_eq!(options.indent(), FormatIndent::Spaces(4));
        assert!(!options.is_excluded(Path::new("addons/main/config.cpp")));
    }

    #[test]
    fn exclude() {
        let options = options("exclude = [\"addons/main/*.hpp\"]").expect("valid");
        assert!(options.is_excluded(Path::new("addons/main/list.hpp")));
        assert!(!options.is_excluded(Path::new("addons/main/config.cpp")));
    }

    #[test]
    fn exclude_not_valid() {
        assert!(options("exclude = [\"a/***/b\"]").is_err());
    }

    #[test]
    fn indent() {
        let indent = |toml| options(toml).map(|options| options.indent());
        assert_eq!(indent("indent = 2"), Ok(FormatIndent::Spaces(2)));
        assert_eq!(indent("indent = \"tab\""), Ok(FormatIndent::Tab));
        assert!(indent("indent = 0").is_err());
        assert!(indent("indent = \"tabs\"").is_err());
    }
}
