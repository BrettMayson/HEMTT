use std::sync::Arc;

use serde::{Deserialize, Serialize};

#[allow(clippy::module_name_repetitions)]
#[derive(PartialEq, Eq, Debug, Clone, Default)]
/// Configuration for the HEMTT preprocessor
pub struct PreprocessorOptions {
    runtime_macros: bool,
    /// Define `__A3_DEBUG__` as `1`, as the game does when started with `-debug`
    ///
    /// Not configurable, used to build the debug code block of SQFC
    debug: bool,
    /// Not configurable, from `--define-macro`
    defined_macros: Arc<[MacroDefinition]>,
    /// Not configurable, from `--undefine-macro`
    undefined_macros: Arc<[String]>,
}

#[derive(PartialEq, Eq, Debug, Clone)]
/// A macro that is defined before a file is preprocessed
pub struct MacroDefinition {
    pub name: String,
    /// `None` is the same as a `#define` with only a name
    pub value: Option<String>,
}

impl PreprocessorOptions {
    #[must_use]
    /// Should the preprocessor ignore all runtime macros?
    pub const fn runtime_macros(&self) -> bool {
        self.runtime_macros
    }

    #[must_use]
    pub const fn with_runtime_macros(mut self, value: bool) -> Self {
        self.runtime_macros = value;
        self
    }

    #[must_use]
    /// Is `__A3_DEBUG__` defined as `1`, as the game does when started with `-debug`
    pub const fn debug(&self) -> bool {
        self.debug
    }

    #[must_use]
    /// Define `__A3_DEBUG__` as `1`, as the game does when started with `-debug`
    pub const fn with_debug(mut self, value: bool) -> Self {
        self.debug = value;
        self
    }

    #[must_use]
    /// Macros that are defined before a file is preprocessed
    ///
    /// The last one is used if there are several with the same name
    pub fn defined_macros(&self) -> &[MacroDefinition] {
        &self.defined_macros
    }

    #[must_use]
    /// Macros that are not defined before a file is preprocessed
    ///
    /// Takes precedence over [`PreprocessorOptions::defined_macros`]
    pub fn undefined_macros(&self) -> &[String] {
        &self.undefined_macros
    }

    #[must_use]
    pub fn with_macros(self, defined: Vec<MacroDefinition>, undefined: Vec<String>) -> Self {
        Self {
            defined_macros: defined.into(),
            undefined_macros: undefined.into(),
            ..self
        }
    }
}

#[allow(clippy::module_name_repetitions)]
#[derive(PartialEq, Eq, Debug, Default, Clone, Serialize, Deserialize)]
pub struct PreprocessorOptionsFile {
    #[serde(default)]
    runtime_macros: Option<bool>,
}

impl From<PreprocessorOptionsFile> for PreprocessorOptions {
    fn from(file: PreprocessorOptionsFile) -> Self {
        Self {
            runtime_macros: file.runtime_macros.unwrap_or(false),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_preprocessor_options() {
        let options = PreprocessorOptions::default().with_runtime_macros(true);
        assert!(options.runtime_macros());
    }

    #[test]
    fn test_preprocessor_options_file() {
        let toml: &'static str = r"
        runtime_macros = true
        ";
        let file: PreprocessorOptionsFile = toml::from_str(toml).expect("Failed to parse TOML");
        let options: PreprocessorOptions = file.into();
        assert!(options.runtime_macros());
    }
}
