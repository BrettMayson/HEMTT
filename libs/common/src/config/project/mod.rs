//! Module for reading HEMTT project files

use std::{collections::HashMap, path::PathBuf, sync::Once};

use hemtt::RuntimeArguments;
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{error::Error, toml_lint::TomlLint};

use super::deprecated;

pub mod files;
pub mod format;
pub mod hemtt;
pub mod inspector;
pub mod lint;
pub mod preprocessor;
pub mod rapify;
pub mod signing;
pub mod version;

#[allow(clippy::module_name_repetitions)]
#[derive(Debug, Clone, PartialEq, Eq)]
/// Configuration for a HEMTT project
pub struct ProjectConfig {
    /// The name of the project
    name: String,
    /// The author of the project, if any
    author: Option<String>,
    /// Prefix for the project
    prefix: String,
    /// Main prefix for the project
    mainprefix: Option<String>,

    /// version of the project
    version: version::VersionConfig,

    /// Properties to be added to built PBOs
    properties: HashMap<String, String>,

    /// Files to be included in the root of the project, supports glob patterns
    files: files::FilesConfig,

    /// Configuration for lints
    lints: lint::LintGroupConfig,

    /// HEMTT command configuration
    hemtt: hemtt::HemttConfig,

    /// Options for `hemtt format`
    format: format::FormatOptions,

    // Preprocessor options
    preprocessor: preprocessor::PreprocessorOptions,

    /// Options of the SQF lints used by the inspector
    inspector: inspector::InspectorOptions,

    // Rapify specific configuration
    rapify: rapify::RapifyConfig,

    /// Signing specific configuration
    signing: signing::SigningConfig,

    /// Runtime specific arguments
    runtime: hemtt::RuntimeArguments,

    /// Expected combined-path prefix variations for the project
    expected_paths: Vec<String>,

    /// toml lints, loaded from .hemtt/lints/*.toml
    toml_lints: Vec<TomlLint>,
}

impl ProjectConfig {
    #[must_use]
    /// The name of the project
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    /// The author of the project, if any
    pub const fn author(&self) -> Option<&String> {
        self.author.as_ref()
    }

    #[must_use]
    /// Prefix for the project
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    #[must_use]
    /// Main prefix for the project
    pub fn mainprefix(&self) -> Option<&str> {
        self.mainprefix.as_deref()
    }

    #[must_use]
    /// version of the project
    pub const fn version(&self) -> &version::VersionConfig {
        &self.version
    }

    #[must_use]
    /// Properties to be added to built PBOs
    pub const fn properties(&self) -> &HashMap<String, String> {
        &self.properties
    }

    #[must_use]
    /// Files to be included in the root of the project, supports glob patterns
    pub const fn files(&self) -> &files::FilesConfig {
        &self.files
    }

    #[must_use]
    /// Configuration for lints
    pub const fn lints(&self) -> &lint::LintGroupConfig {
        &self.lints
    }

    #[must_use]
    /// HEMTT specific configuration
    pub const fn hemtt(&self) -> &hemtt::HemttConfig {
        &self.hemtt
    }

    #[must_use]
    /// Options for `hemtt format`
    pub const fn format(&self) -> &format::FormatOptions {
        &self.format
    }

    #[must_use]
    /// Preprocessor specific configuration
    pub const fn preprocessor(&self) -> &preprocessor::PreprocessorOptions {
        &self.preprocessor
    }

    #[must_use]
    /// Options of the SQF lints used by the inspector
    pub const fn inspector(&self) -> &inspector::InspectorOptions {
        &self.inspector
    }

    #[must_use]
    /// Rapify specific configuration
    pub const fn rapify(&self) -> &rapify::RapifyConfig {
        &self.rapify
    }

    #[must_use]
    /// Signing specific configuration
    pub const fn signing(&self) -> &signing::SigningConfig {
        &self.signing
    }

    #[must_use]
    /// HEMTT specific configuration
    pub const fn runtime(&self) -> &hemtt::RuntimeArguments {
        &self.runtime
    }

    #[must_use]
    /// Expected combined-path prefix variations for the project
    /// Index 0 is always the non-leading backslash variation
    /// e.g. `["z\ace\", "\z\ace\", "z/ace/", "/z/ace/"]`
    pub fn expected_paths(&self) -> &[String] {
        &self.expected_paths
    }

    #[must_use]
    /// toml lints, loaded from .hemtt/lints/*.toml
    pub const fn toml_lints(&self) -> &Vec<TomlLint> {
        &self.toml_lints
    }

    /// Read a project file from disk
    ///
    /// # Errors
    /// [`crate::error::Error::Io`] if the file cannot be read
    /// [`crate::error::Error::Toml`] if the file is not valid toml
    /// [`crate::error::Error::Prefix`] if the prefix is invalid
    pub fn from_file(path: &std::path::Path) -> Result<Self, Error> {
        ProjectFile::from_file(path)?.try_into()
    }

    #[must_use]
    pub fn with_runtime(self, runtime: RuntimeArguments) -> Self {
        Self { runtime, ..self }
    }

    #[must_use]
    pub fn with_preprocessor(self, preprocessor: preprocessor::PreprocessorOptions) -> Self {
        Self {
            preprocessor,
            ..self
        }
    }

    #[must_use]
    fn gen_expected_paths(prefix: &String, mainprefix: Option<&String>) -> Vec<String> {
        let path = mainprefix
            .map_or_else(
                || format!("{prefix}\\"),
                |mainprefix| format!("{mainprefix}\\{prefix}\\"),
            )
            .to_ascii_lowercase();
        vec![
            path.clone(),
            format!(r"\{path}"),
            path.replace('\\', "/"),
            format!(r"\{path}").replace('\\', "/"),
        ]
    }
}

#[allow(clippy::module_name_repetitions)]
#[derive(PartialEq, Eq, Debug, Clone, Serialize, Deserialize)]
/// Configuration for a project
pub struct ProjectFile {
    /// The name of the project
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// The author of the project, if any
    author: Option<String>,
    /// Prefix for the project
    prefix: String,
    /// Main prefix for the project
    mainprefix: Option<String>,

    #[serde(default)]
    /// version of the project
    version: version::VersionSectionFile,

    #[serde(default)]
    /// Properties to be added to built PBOs
    properties: HashMap<String, String>,

    #[serde(default)]
    /// Files to be included in the root of the project, supports glob patterns
    files: files::FilesSectionFile,

    #[serde(default)]
    /// Lint configuration
    lints: lint::LintSectionFile,

    #[serde(default)]
    hemtt: hemtt::HemttSectionFile,

    #[serde(default)]
    format: format::FormatSectionFile,

    #[serde(default)]
    preprocessor: preprocessor::PreprocessorOptionsFile,

    #[serde(default)]
    rapify: rapify::RapifySectionFile,

    #[serde(default)]
    signing: signing::SigningSectionFile,

    #[serde(skip)]
    meta_path: PathBuf,
}

static DEPRECATION: Once = Once::new();

impl ProjectFile {
    pub fn from_file(path: &std::path::Path) -> Result<Self, Error> {
        Self::from_str(&fs_err::read_to_string(path)?, &path.display().to_string())
    }

    pub fn from_str(content: &str, path: &str) -> Result<Self, Error> {
        DEPRECATION.call_once(|| {
            if content.contains("[hemtt.launch]") {
                deprecated(path, "[hemtt.launch]", "[hemtt.launch.default]", None);
            }

            if content.contains("[asc]") {
                warn!("ASC config is no longer used");
            }

            if content.contains("[lint]") {
                warn!("lint config is no longer used");
            }
        });

        let mut config: Self =
            toml::from_str(&content.replace("[hemtt.launch]", "[hemtt.launch.default]"))?;

        config.meta_path = PathBuf::from(path);

        Ok(config)
    }
}

impl TryFrom<ProjectFile> for ProjectConfig {
    type Error = Error;

    fn try_from(file: ProjectFile) -> Result<Self, Self::Error> {
        if file.prefix.is_empty() {
            return Err(Error::Prefix(crate::prefix::Error::Empty));
        }

        let expected_paths = Self::gen_expected_paths(&file.prefix, file.mainprefix.as_ref());
        let ret = Self {
            hemtt: file.hemtt.into_config(&file.meta_path, &file.prefix)?,
            name: file.name,
            author: file.author,
            prefix: file.prefix,
            mainprefix: file.mainprefix,
            version: file.version.try_into()?,
            properties: file.properties,
            files: file.files.into(),
            lints: file.lints.into(),
            format: file.format.into(),
            preprocessor: file.preprocessor.into(),
            inspector: inspector::InspectorOptions::default(),
            rapify: file.rapify.into(),
            signing: file.signing.into(),
            runtime: RuntimeArguments::default(),
            expected_paths,
            toml_lints: crate::toml_lint::load_toml_lints(&file.meta_path)?,
        };

        let mut lints_path = file.meta_path;
        lints_path.set_file_name("lints.toml");
        let lints_source = if lints_path.exists() {
            if ret.lints.is_empty() {
                let lints_source = fs_err::read_to_string(&lints_path)?;
                if lints_source.contains("[lints.") {
                    return Err(Error::ConfigInvalid(
                        "Configs in `lints.toml` do not need to be under `[lints.*]`.".to_string(),
                    ));
                }
                toml::from_str::<lint::LintSectionFile>(&lints_source)?.into()
            } else {
                return Err(Error::LintsConfigConflict);
            }
        } else {
            ret.lints
        };

        Ok(Self {
            inspector: inspector::InspectorOptions::from_lints(&lints_source)?,
            lints: lints_source,
            ..ret
        })
    }
}

mod test_helper {
    use std::collections::HashMap;

    use super::{files, format, hemtt, lint, preprocessor, rapify, signing, version};

    impl super::ProjectConfig {
        #[must_use]
        /// Create a test project configuration
        ///
        /// # Panics
        /// Panics if the test project cannot be converted
        pub fn test_project() -> Self {
            super::ProjectFile {
                name: "Advanced Banana Environment".to_string(),
                author: Some("ACE Team".to_string()),
                prefix: "abe".to_string(),
                mainprefix: None,
                version: version::VersionSectionFile::default(),
                properties: HashMap::default(),
                files: files::FilesSectionFile::default(),
                lints: lint::LintSectionFile::default(),
                hemtt: hemtt::HemttSectionFile::default(),
                format: format::FormatSectionFile::default(),
                rapify: rapify::RapifySectionFile::default(),
                preprocessor: preprocessor::PreprocessorOptionsFile::default(),
                signing: signing::SigningSectionFile::default(),
                meta_path: std::path::PathBuf::default(),
            }
            .try_into()
            .expect("Failed to convert test ProjectFile to ProjectConfig")
        }
    }

    #[test]
    fn test_test_project() {
        let _ = super::ProjectConfig::test_project();
    }
}
