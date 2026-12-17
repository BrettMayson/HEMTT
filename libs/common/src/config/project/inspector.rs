//! Options of the SQF lints that the inspector needs while it runs, before the lints do

use serde::{Deserialize, de::DeserializeOwned};

use super::lint::LintGroupConfig;
use crate::error::Error;

/// The lint with the options for headers and function calls
const INVALID_ARGS: &str = "invalid_args";
/// The lint with the variables to ignore
const UNDEFINED: &str = "undefined";

#[allow(clippy::module_name_repetitions)]
#[derive(PartialEq, Eq, Debug, Clone, Default)]
/// Configuration for inspector options
pub struct InspectorOptions {
    /// variable names to never report as undefined
    ignored_variables: Vec<String>,
    /// function prefixes to check for when calling
    check_function_calls: Vec<String>,
    /// header regex
    header_regex: String,
    /// header regex for a line
    header_line_regex: String,
}

impl InspectorOptions {
    /// Read the options from the SQF lints they belong to
    ///
    /// # Errors
    /// [`Error::ConfigInvalid`] if an option has the wrong type, or a header regex can't be used
    pub fn from_lints(lints: &LintGroupConfig) -> Result<Self, Error> {
        let header_regex: String = option(lints, INVALID_ARGS, "header_regex")?.unwrap_or_default();
        let header_line_regex: String =
            option(lints, INVALID_ARGS, "header_line_regex")?.unwrap_or_default();
        if !header_regex.is_empty() && !Self::is_header_preset(&header_regex) {
            if header_line_regex.is_empty() {
                return Err(Error::ConfigInvalid(format!(
                    "`header_regex` of the `{INVALID_ARGS}` lint needs `header_line_regex`, unless it is `ace` or `cba`"
                )));
            }
            for (key, regex) in [
                ("header_regex", &header_regex),
                ("header_line_regex", &header_line_regex),
            ] {
                regex::Regex::new(regex).map_err(|e| {
                    Error::ConfigInvalid(format!(
                        "`{key}` of the `{INVALID_ARGS}` lint is not a valid regex: {e}"
                    ))
                })?;
            }
        }
        Ok(Self {
            ignored_variables: option(lints, UNDEFINED, "ignore")?.unwrap_or_default(),
            // opt-in
            check_function_calls: option::<VectorOrBoolWildcard>(
                lints,
                INVALID_ARGS,
                "check_function_calls",
            )?
            .map_or_default(|value| value.to_vec()),
            // opt-in, either preset or actual regex
            header_regex,
            header_line_regex,
        })
    }

    /// If a `header_regex` is the name of a built-in header format
    #[must_use]
    pub fn is_header_preset(header_regex: &str) -> bool {
        ["ace", "cba"]
            .iter()
            .any(|preset| header_regex.eq_ignore_ascii_case(preset))
    }
    #[must_use]
    pub fn ignored_variables(&self) -> &[String] {
        &self.ignored_variables
    }
    #[must_use]
    pub fn check_function_calls(&self) -> &[String] {
        &self.check_function_calls
    }
    #[must_use]
    pub fn with_check_function_calls(mut self, value: Vec<String>) -> Self {
        self.check_function_calls = value;
        self
    }
    #[must_use]
    pub fn header_regex(&self) -> &str {
        &self.header_regex
    }
    #[must_use]
    pub fn with_header_regex(mut self, value: String) -> Self {
        self.header_regex = value;
        self
    }
    #[must_use]
    pub fn header_line_regex(&self) -> &str {
        &self.header_line_regex
    }
    #[must_use]
    pub fn with_header_line_regex(mut self, value: String) -> Self {
        self.header_line_regex = value;
        self
    }
}

/// Read an option of an SQF lint
fn option<T: DeserializeOwned>(
    lints: &LintGroupConfig,
    lint: &str,
    key: &str,
) -> Result<Option<T>, Error> {
    let Some(value) = lints.sqf().get(lint).and_then(|lint| lint.option(key)) else {
        return Ok(None);
    };
    value.clone().try_into().map(Some).map_err(|e| {
        Error::ConfigInvalid(format!(
            "`{key}` of the `{lint}` lint is not valid: {}",
            e.message()
        ))
    })
}

#[derive(Deserialize)]
#[serde(untagged, expecting = "expected `true`, `false` or a list of prefixes")]
enum VectorOrBoolWildcard {
    Vec(Vec<String>),
    Bool(bool),
}
impl VectorOrBoolWildcard {
    /// false becomes empty vec, true becomes vec with wildcard "*"
    fn to_vec(&self) -> Vec<String> {
        match self {
            Self::Vec(v) => v.iter().map(|s| s.to_lowercase()).collect(),
            Self::Bool(true) => vec!["*".to_string()],
            Self::Bool(false) => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::project::lint::LintSectionFile;

    fn options(toml: &str) -> Result<InspectorOptions, Error> {
        let file: LintSectionFile = toml::from_str(toml).expect("Failed to parse TOML");
        InspectorOptions::from_lints(&file.into())
    }

    #[test]
    fn defaults() {
        for toml in ["", "[sqf]\ninvalid_args = false\nundefined = true"] {
            assert_eq!(
                options(toml).expect("valid options"),
                InspectorOptions::default()
            );
        }
    }

    #[test]
    fn from_lint_options() {
        let options = options(
            r#"
[sqf.invalid_args]
options.check_function_calls = true
options.header_regex = "ace"

[sqf.undefined]
options.ignore = ["_myVar"]
"#,
        )
        .expect("valid options");
        assert_eq!(options.ignored_variables(), ["_myVar"]);
        assert_eq!(options.check_function_calls(), ["*"]);
        assert_eq!(options.header_regex(), "ace");
        assert_eq!(options.header_line_regex(), "");
    }

    #[test]
    fn invalid_options_are_errors() {
        for toml in [
            "header_regex = \"(unclosed\"\noptions.header_line_regex = \"a\"",
            "header_regex = \"a\"\noptions.header_line_regex = \"(unclosed\"",
            "header_regex = \"a\"",
            "header_regex = 1",
            "check_function_calls = \"ace_\"",
        ] {
            let toml = format!("[sqf.invalid_args]\noptions.{toml}");
            assert!(options(&toml).is_err(), "{toml}");
        }
    }
}
