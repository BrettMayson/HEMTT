use std::sync::{Arc, Mutex};

use hemtt_common::{
    config::{ProjectConfig, RuntimeArguments},
    toml_lint::{TomlLintConfigTarget, TomlLintDef},
};
use hemtt_workspace::{
    addons::{
        Addon, ConfigDependencies, DefinedFunctions, Localizations, MagazineWellInfo, QuotedCode,
    },
    lint::LintManager,
    lint_manager,
    reporting::{Codes, Processed, TomlLintCode},
};

mod cfgpatch;
mod chumsky;

pub mod lints {
    automod::dir!(pub "src/analyze/lints");
}

#[derive(Default)]
pub struct LintData {
    pub(crate) path: String,
    pub(crate) localizations: Arc<Mutex<Localizations>>,
    pub(crate) functions_defined: Arc<Mutex<DefinedFunctions>>,
    pub(crate) magazine_well_info: Arc<Mutex<MagazineWellInfo>>,
    pub(crate) quoted_code: Arc<Mutex<Vec<QuotedCode>>>,
    pub(crate) dependencies: Arc<Mutex<ConfigDependencies>>,
}
impl LintData {
    fn clone_with_path(&self, path: String) -> Self {
        Self {
            path,
            localizations: self.localizations.clone(),
            functions_defined: self.functions_defined.clone(),
            magazine_well_info: self.magazine_well_info.clone(),
            quoted_code: self.quoted_code.clone(),
            dependencies: self.dependencies.clone(),
        }
    }
    pub(crate) fn unpack(
        self,
    ) -> (
        Localizations,
        DefinedFunctions,
        MagazineWellInfo,
        Vec<QuotedCode>,
        ConfigDependencies,
    ) {
        debug_assert_eq!(Arc::strong_count(&self.localizations), 1);
        (
            Arc::try_unwrap(self.localizations)
                .expect("not poisoned")
                .into_inner()
                .expect("not poisoned"),
            Arc::try_unwrap(self.functions_defined)
                .expect("not poisoned")
                .into_inner()
                .expect("not poisoned"),
            Arc::try_unwrap(self.magazine_well_info)
                .expect("not poisoned")
                .into_inner()
                .expect("not poisoned"),
            Arc::try_unwrap(self.quoted_code)
                .expect("not poisoned")
                .into_inner()
                .expect("not poisoned"),
            Arc::try_unwrap(self.dependencies)
                .expect("not poisoned")
                .into_inner()
                .expect("not poisoned"),
        )
    }
}

lint_manager!(config, vec![]);

pub use cfgpatch::CfgPatch;
pub use chumsky::ChumskyCode;

use crate::{Array, Class, Config, Expression, Item, Number, Property, Str, Value};

/// Trait for rapifying objects
pub trait Analyze: Sized + 'static {
    fn analyze(
        &self,
        data: &LintData,
        project: Option<&ProjectConfig>,
        processed: &Processed,
        manager: &LintManager<LintData>,
    ) -> Codes {
        let mut codes = vec![];
        codes.extend(manager.run(data, project, Some(processed), self));
        codes
    }
}

impl Analyze for Str {}
impl Analyze for Number {}
impl Analyze for Expression {}

impl Analyze for Config {
    fn analyze(
        &self,
        data: &LintData,
        project: Option<&ProjectConfig>,
        processed: &Processed,
        manager: &LintManager<LintData>,
    ) -> Codes {
        let mut codes = vec![];
        codes.extend(manager.run(data, project, Some(processed), self));
        codes.extend(manager.run(data, project, Some(processed), &self.to_class()));
        codes.extend(
            self.0
                .iter()
                .flat_map(|p| p.analyze(data, project, processed, manager)),
        );
        codes
    }
}

impl Analyze for Class {
    fn analyze(
        &self,
        data: &LintData,
        project: Option<&ProjectConfig>,
        processed: &Processed,
        manager: &LintManager<LintData>,
    ) -> Codes {
        let mut codes = vec![];
        codes.extend(manager.run(data, project, Some(processed), self));
        codes.extend(match self {
            Self::External { .. } => vec![],
            Self::Local { properties, .. } | Self::Root { properties, .. } => {
                let data = data.clone_with_path(self.name().map_or_else(
                    || data.path.clone(),
                    |name| format!("{}/{}", data.path, name.value),
                ));
                properties
                    .iter()
                    .flat_map(|p| p.analyze(&data, project, processed, manager))
                    .collect::<Vec<_>>()
            }
        });
        codes
    }
}

impl Analyze for Property {
    fn analyze(
        &self,
        data: &LintData,
        project: Option<&ProjectConfig>,
        processed: &Processed,
        manager: &LintManager<LintData>,
    ) -> Codes {
        let mut codes = vec![];
        codes.extend(manager.run(data, project, Some(processed), self));
        codes.extend(match self {
            Self::Entry { value, .. } => {
                let data = data.clone_with_path(format!("{}.{}", data.path, self.name().value));
                value.analyze(&data, project, processed, manager)
            }
            Self::Class(c) => c.analyze(data, project, processed, manager),
            Self::Delete(_) | Self::MissingSemicolon(_, _) | Self::ExtraSemicolon(_, _) => vec![],
        });
        codes
    }
}

impl Analyze for Value {
    fn analyze(
        &self,
        data: &LintData,
        project: Option<&ProjectConfig>,
        processed: &Processed,
        manager: &LintManager<LintData>,
    ) -> Codes {
        let mut codes = vec![];
        codes.extend(manager.run(data, project, Some(processed), self));
        codes.extend(match self {
            Self::Str(s) => s.analyze(data, project, processed, manager),
            Self::Number(n) => n.analyze(data, project, processed, manager),
            Self::Expression(e) => e.analyze(data, project, processed, manager),
            Self::Array(a) | Self::UnexpectedArray(a) => {
                a.analyze(data, project, processed, manager)
            }
            Self::Invalid(_) => {
                vec![]
            }
        });
        codes
    }
}

impl Analyze for Array {
    fn analyze(
        &self,
        data: &LintData,
        project: Option<&ProjectConfig>,
        processed: &Processed,
        manager: &LintManager<LintData>,
    ) -> Codes {
        let mut codes = vec![];
        codes.extend(manager.run(data, project, Some(processed), self));
        codes.extend(
            self.items
                .iter()
                .flat_map(|i| i.analyze(data, project, processed, manager)),
        );
        codes
    }
}

impl Analyze for Item {
    fn analyze(
        &self,
        data: &LintData,
        project: Option<&ProjectConfig>,
        processed: &Processed,
        manager: &LintManager<LintData>,
    ) -> Codes {
        let mut codes = vec![];
        codes.extend(manager.run(data, project, Some(processed), self));
        codes.extend(match self {
            Self::Str(s) => s.analyze(data, project, processed, manager),
            Self::Number(n) => n.analyze(data, project, processed, manager),
            Self::Array(a) => a
                .iter()
                .flat_map(|i| i.analyze(data, project, processed, manager))
                .collect::<Vec<_>>(),
            Self::Expression(e) => e.analyze(data, project, processed, manager),
            Self::Invalid(_) => {
                vec![]
            }
        });
        codes
    }
}

#[must_use]
#[allow(clippy::ptr_arg)]
pub fn lint_all(project: Option<&ProjectConfig>, addons: &Vec<Addon>) -> Codes {
    let mut manager = LintManager::new(
        project.map_or_else(Default::default, |project| project.lints().config().clone()),
        project.map_or_else(RuntimeArguments::default, |p| p.runtime().clone()),
    )
    .with_group("config");
    let _e = manager.extend(
        crate::analyze::CONFIG_LINTS
            .iter()
            .map(|l| (**l).clone())
            .collect::<Vec<_>>(),
    );
    let mut codes = manager.check_config_usage("config", "c");
    codes.extend(manager.run(&LintData::default(), project, None, addons));
    codes
}

pub fn analyze_toml(
    _config: &Config,
    source: &str,
    path: &hemtt_workspace::WorkspacePath,
    project: Option<&ProjectConfig>,
    _processed: &Processed,
) -> Codes {
    let Some(lints) = project.map(hemtt_common::config::ProjectConfig::toml_lints) else {
        return Vec::new();
    };
    if lints.is_empty() {
        return Vec::new();
    }
    let mut codes = Codes::new();
    for lint in lints {
        let Some(TomlLintDef::Patterns(patterns)) = lint.config().get(&TomlLintConfigTarget::File)
        else {
            continue;
        };
        for range in lint.run_file(source, patterns) {
            codes.push(Arc::new(TomlLintCode::new_file(lint, range, path)));
        }
    }
    codes
}
