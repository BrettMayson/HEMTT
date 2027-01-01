#![allow(clippy::module_name_repetitions)]

//! Read the project configuration into a [`ProjectConfig`] struct

use tracing::warn;

mod addon;
mod global;
mod pdrive;
mod project;

pub use addon::AddonConfig;
pub use global::{CONFIG_DIR_VAR, GlobalConfig};
pub use pdrive::PDriveOption;
pub use project::{
    ProjectConfig,
    format::{FormatIndent, FormatOptions},
    hemtt::{
        RuntimeArguments,
        launch::LaunchOptions,
        paa::Argb8Option,
        publish::{AdditionalPreview, PublishOptions, Visibility},
    },
    inspector::InspectorOptions,
    lint::{LintConfig, LintConfigOverride, LintEnabled, NamePatterns},
    preprocessor::{MacroDefinition, PreprocessorOptions},
    rapify::AutoAdd,
};

fn deprecated(file: &str, key: &str, replacement: &str, info: Option<&str>) {
    warn!(
        "Use of deprecated key '{}' in '{}'. Use '{}' instead.{}",
        key,
        file,
        replacement,
        info.map_or_default(|i| format!("\n  {i}"))
    );
}
