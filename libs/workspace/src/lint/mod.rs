pub mod macros;

use std::{
    any::TypeId,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use codespan_reporting::diagnostic::Severity;
use hemtt_common::config::{
    LintConfig, LintConfigOverride, LintEnabled, ProjectConfig, RuntimeArguments,
};

use crate::{
    addons::Addon,
    reporting::{Code, Codes, Diagnostic, Processed, Suppression, Token},
};

pub trait Lint<D>: Sync + Send {
    fn display(&self) -> bool {
        true
    }
    fn ident(&self) -> &'static str;
    /// Names it had before, that still work in configs and `#pragma hemtt suppress`
    fn aliases(&self) -> &'static [&'static str] {
        &[]
    }
    fn sort(&self) -> u32 {
        0
    }
    fn doc_ident(&self) -> String {
        format!("{:02}", (self.sort() / 10))
    }
    fn description(&self) -> &'static str;
    fn documentation(&self) -> &'static str;
    fn default_config(&self) -> LintConfig;
    fn minimum_severity(&self) -> Severity {
        self.default_config().minimum_severity()
    }
    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<D>>>;
}

#[allow(unused_variables, clippy::module_name_repetitions)]
pub trait LintRunner<D> {
    type Target: std::any::Any;

    fn run(
        &self,
        project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        runtime: &RuntimeArguments,
        target: &Self::Target,
        data: &D,
    ) -> Codes {
        vec![]
    }
}

pub trait AnyLintRunner<D>: Send + Sync {
    /// The type of the targets it runs for
    fn target(&self) -> TypeId;
    fn run(
        &self,
        project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        runtime: &RuntimeArguments,
        target: &dyn std::any::Any,
        data: &D,
    ) -> Codes;
}

impl<T: LintRunner<D> + Send + Sync, D> AnyLintRunner<D> for T {
    fn target(&self) -> TypeId {
        TypeId::of::<T::Target>()
    }

    fn run(
        &self,
        project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        runtime: &RuntimeArguments,
        target: &dyn std::any::Any,
        data: &D,
    ) -> Codes {
        target
            .downcast_ref::<T::Target>()
            .map_or_else(std::vec::Vec::new, |target| {
                self.run(project, config, processed, runtime, target, data)
            })
    }
}

#[allow(unused_variables, clippy::module_name_repetitions)]
pub trait LintGroupRunner<D> {
    type Target: std::any::Any;

    fn run(
        &self,
        project: Option<&ProjectConfig>,
        config: &HashMap<String, LintConfig>,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Self::Target,
        data: &D,
    ) -> Codes {
        vec![]
    }
}

pub trait AnyLintGroupRunner<D>: Send + Sync {
    /// The type of the targets it runs for
    fn target(&self) -> TypeId;
    fn run(
        &self,
        project: Option<&ProjectConfig>,
        config: &HashMap<String, LintConfig>,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &dyn std::any::Any,
        data: &D,
    ) -> Codes;
}

impl<T: LintGroupRunner<D> + Send + Sync, D> AnyLintGroupRunner<D> for T {
    fn target(&self) -> TypeId {
        TypeId::of::<T::Target>()
    }

    fn run(
        &self,
        project: Option<&ProjectConfig>,
        config: &HashMap<String, LintConfig>,
        processed: Option<&Processed>,
        runtime: &hemtt_common::config::RuntimeArguments,
        target: &dyn std::any::Any,
        data: &D,
    ) -> Codes {
        target
            .downcast_ref::<T::Target>()
            .map_or_else(std::vec::Vec::new, |target| {
                self.run(project, config, processed, runtime, target, data)
            })
    }
}

pub type Lints<D> = Vec<Arc<Box<dyn Lint<D>>>>;
type LintWithConfig<D> = (Arc<Box<dyn Lint<D>>>, LintConfig);

struct EnabledLint<D> {
    lint: Arc<Box<dyn Lint<D>>>,
    config: LintConfig,
    runners: Vec<Box<dyn AnyLintRunner<D>>>,
}

struct EnabledGroup<D> {
    configs: HashMap<String, LintConfig>,
    runner: Box<dyn AnyLintGroupRunner<D>>,
}

#[allow(clippy::module_name_repetitions)]
pub struct LintManager<D> {
    lints: Vec<EnabledLint<D>>,
    /// The runners for each type of target, as the lint and one of its runners
    runners: HashMap<TypeId, Vec<(usize, usize)>>,
    groups: Vec<EnabledGroup<D>>,
    configs: HashMap<String, LintConfigOverride>,
    used_configs: HashSet<String>,
    runtime: RuntimeArguments,
    /// What the lints are for in a `#pragma hemtt suppress`, like `sqf`
    group: Option<&'static str>,
    /// Every lint and its number, also the ones that are not enabled
    known: BTreeMap<&'static str, u32>,
    /// The current name for each previous name of a lint
    aliases: HashMap<&'static str, &'static str>,
}

impl<D> LintManager<D> {
    #[must_use]
    pub fn new(configs: HashMap<String, LintConfigOverride>, runtime: RuntimeArguments) -> Self {
        Self {
            lints: vec![],
            runners: HashMap::new(),
            groups: vec![],
            configs,
            used_configs: HashSet::new(),
            runtime,
            group: None,
            known: BTreeMap::new(),
            aliases: HashMap::new(),
        }
    }

    #[must_use]
    /// Allow the lints to be suppressed with `#pragma hemtt suppress group.lint`
    pub const fn with_group(mut self, group: &'static str) -> Self {
        self.group = Some(group);
        self
    }

    /// Push a lint into the manager
    ///
    /// # Errors
    /// Returns a list of codes if the lint config is invalid
    pub fn push(&mut self, lint: Arc<Box<dyn Lint<D>>>) -> Result<(), Codes> {
        self.extend(vec![lint])
    }

    /// Extend the manager with a list of lints
    ///
    /// # Errors
    /// Returns a list of codes if the lint config is invalid
    pub fn extend(&mut self, lints: Lints<D>) -> Result<(), Codes> {
        for (lint, config) in self.check_and_filter(lints)? {
            let runners = lint.runners();
            for (index, runner) in runners.iter().enumerate() {
                self.runners
                    .entry(runner.target())
                    .or_default()
                    .push((self.lints.len(), index));
            }
            self.lints.push(EnabledLint {
                lint,
                config,
                runners,
            });
        }
        Ok(())
    }

    /// Push a group of lints into the manager
    ///
    /// # Errors
    /// Returns a list of codes if the lint config is invalid
    pub fn push_group(
        &mut self,
        lints: Lints<D>,
        runner: Box<dyn AnyLintGroupRunner<D>>,
    ) -> Result<(), Codes> {
        let configs = self
            .check_and_filter(lints)?
            .into_iter()
            .map(|(lint, config)| (lint.ident().to_string(), config))
            .collect::<HashMap<_, _>>();
        if !configs.is_empty() {
            self.groups.push(EnabledGroup { configs, runner });
        }
        Ok(())
    }

    /// Returns the lints that are enabled with their config, or codes if the config is invalid
    fn check_and_filter(&mut self, lints: Lints<D>) -> Result<Vec<LintWithConfig<D>>, Codes> {
        fn enabled(ident: &str, config: &LintConfig, runtime: &RuntimeArguments) -> bool {
            config.enabled() == LintEnabled::Enabled
                || (runtime.is_pedantic() && config.enabled() == LintEnabled::Pedantic)
                || runtime.explicit_lints().iter().any(|l| l == ident)
        }
        let mut enabled_lints = vec![];
        let mut errors: Codes = vec![];
        for lint in lints {
            self.known.insert(lint.ident(), lint.sort() / 10);
            self.aliases
                .extend(lint.aliases().iter().map(|alias| (*alias, lint.ident())));
            if self.lints.iter().any(|l| l.lint.ident() == lint.ident()) {
                errors.push(Arc::new(InvalidLintConfig {
                    message: format!("lint `{}` already exists", lint.ident()),
                }));
            }
            let mut config = lint.default_config();
            if let Some((name, config_override)) = std::iter::once(&lint.ident())
                .chain(lint.aliases())
                .find_map(|name| self.configs.get_key_value(*name))
            {
                self.used_configs.insert(name.clone());
                config = config_override.apply(config);
                if config.severity() < lint.minimum_severity() {
                    errors.push(Arc::new(InvalidLintConfig {
                        message: format!(
                            "lint `{}` severity is lower than minimum severity of {:?}",
                            lint.ident(),
                            lint.minimum_severity(),
                        ),
                    }));
                }
                if !enabled(lint.ident(), &config, &self.runtime)
                    && lint.minimum_severity() == Severity::Error
                {
                    errors.push(Arc::new(InvalidLintConfig {
                        message: format!("lint `{}` cannot be disabled", lint.ident()),
                    }));
                }
            }
            if enabled(lint.ident(), &config, &self.runtime) {
                enabled_lints.push((lint, config));
            }
        }
        if errors.is_empty() {
            Ok(enabled_lints)
        } else {
            Err(errors)
        }
    }

    pub fn run<T: std::any::Any>(
        &self,
        data: &D,
        project: Option<&ProjectConfig>,
        processed: Option<&Processed>,
        target: &T,
    ) -> Codes {
        let typ = TypeId::of::<T>();
        let mut codes = Codes::new();
        // lints for the whole project don't have a file, the addons kept what is suppressed
        let of_addons = (target as &dyn std::any::Any)
            .downcast_ref::<Vec<Addon>>()
            .filter(|_| processed.is_none())
            .map_or_else(Vec::new, |addons| {
                addons
                    .iter()
                    .flat_map(|addon| addon.build_data().suppressions())
                    .collect::<Vec<_>>()
            });
        let suppressions = processed.map_or(of_addons.as_slice(), Processed::suppressions);
        for (lint, runner) in self.runners.get(&typ).into_iter().flatten() {
            let lint = &self.lints[*lint];
            let mut found = lint.runners[*runner].run(
                project,
                &lint.config,
                processed,
                &self.runtime,
                target,
                data,
            );
            found.retain(|code| !self.is_suppressed(lint.lint.ident(), code, suppressions));
            codes.append(&mut found);
        }
        for group in self
            .groups
            .iter()
            .filter(|group| group.runner.target() == typ)
        {
            let mut found = group.runner.run(
                project,
                &group.configs,
                processed,
                &self.runtime,
                target,
                data,
            );
            // only the link of a code has which lint of the group it is from
            found.retain(|code| {
                code.link()
                    .and_then(|link| link.rsplit_once('#'))
                    .is_none_or(|(_, lint)| !self.is_suppressed(lint, code, suppressions))
            });
            codes.append(&mut found);
        }
        codes
    }

    fn is_suppressed(
        &self,
        lint: &str,
        code: &Arc<dyn Code>,
        suppressions: &[Suppression],
    ) -> bool {
        let Some(group) = self.group.filter(|_| !suppressions.is_empty()) else {
            return false;
        };
        code.diagnostic().is_some_and(|diagnostic| {
            diagnostic
                .labels
                .iter()
                .find(|label| label.is_primary())
                .is_some_and(|label| {
                    suppressions.iter().any(|suppression| {
                        let name = self
                            .aliases
                            .get(suppression.lint.as_str())
                            .filter(|ident| **ident == lint)
                            .map_or(lint, |_| suppression.lint.as_str());
                        suppression.covers(group, name, label.file(), label.range().start)
                    })
                })
        })
    }

    #[must_use]
    /// Checks that the lints that a file suppresses exist
    pub fn check_suppressions(&self, processed: &Processed) -> Codes {
        let mut seen = HashSet::new();
        processed
            .suppressions()
            .iter()
            .filter(|suppression| {
                self.group == Some(suppression.group.as_str())
                    && !self.known.contains_key(suppression.lint.as_str())
                    && !self.aliases.contains_key(suppression.lint.as_str())
                    && seen.insert(&suppression.token)
            })
            .map(|suppression| {
                Arc::new(UnknownSuppression {
                    token: suppression.token.clone(),
                    similar: hemtt_common::similar_values(
                        &suppression.lint,
                        &self.known.keys().copied().collect::<Vec<_>>(),
                    )
                    .into_iter()
                    .map(ToString::to_string)
                    .collect(),
                }) as Arc<dyn Code>
            })
            .collect()
    }

    #[must_use]
    /// Checks configured lints and reports entries that are unused.
    /// # Panics
    pub fn check_config_usage(&self, lint_name: &str, lint_prefix: &str) -> Codes {
        let known = self.known.keys().copied().collect::<Vec<_>>();
        self.configs
            .keys()
            .filter(|config| !self.used_configs.contains(*config))
            .map(|config| {
                let mut possible = self
                    .known
                    .iter()
                    .filter(|(_, number)| {
                        [
                            format!("{lint_prefix}{number:02}"),
                            format!("L-{lint_prefix}{number:02}"),
                            format!("{number:02}"),
                        ]
                        .iter()
                        .any(|code| config.eq_ignore_ascii_case(code))
                    })
                    .map(|(ident, _)| *ident)
                    .collect::<Vec<_>>();
                if possible.is_empty() {
                    possible = hemtt_common::similar_values(config, &known);
                }
                let possible = (!possible.is_empty()).then(|| {
                    let names = possible
                        .iter()
                        .map(|ident| format!("`{lint_name}.{ident}`"))
                        .collect::<Vec<_>>();
                    format!("did you mean {}?", names.join(", "))
                });
                Arc::new(UnusedLintConfig {
                    message: format!(
                        "lint config `{lint_name}.{config}` does not exist and has no effect"
                    ),
                    possible,
                }) as Arc<dyn Code>
            })
            .collect()
    }
}

struct InvalidLintConfig {
    message: String,
}
impl Code for InvalidLintConfig {
    fn ident(&self) -> &'static str {
        "ILC"
    }

    fn message(&self) -> String {
        self.message.clone()
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

struct UnknownSuppression {
    token: Arc<Token>,
    similar: Vec<String>,
}
impl Code for UnknownSuppression {
    fn ident(&self) -> &'static str {
        "ULS"
    }
    fn token(&self) -> Option<&Token> {
        Some(&self.token)
    }
    fn message(&self) -> String {
        format!("unknown lint `{}` in #pragma suppress", self.token.symbol())
    }
    fn label_message(&self) -> String {
        "unknown lint".to_string()
    }
    fn severity(&self) -> Severity {
        Severity::Warning
    }
    fn help(&self) -> Option<String> {
        if self.similar.is_empty() {
            return None;
        }
        Some(format!("did you mean `{}`?", self.similar.join("`, `")))
    }
}

struct UnusedLintConfig {
    message: String,
    possible: Option<String>,
}
impl Code for UnusedLintConfig {
    fn ident(&self) -> &'static str {
        "ULC"
    }
    fn message(&self) -> String {
        self.message.clone()
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
    fn severity(&self) -> Severity {
        Severity::Warning
    }
    fn help(&self) -> Option<String> {
        self.possible.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TypeA;
    struct TypeB;
    struct TypeC;

    struct CodeA;
    impl Code for CodeA {
        fn ident(&self) -> &'static str {
            "CodeA"
        }

        fn message(&self) -> String {
            "CodeA".to_string()
        }

        fn label_message(&self) -> String {
            "CodeA".to_string()
        }

        fn help(&self) -> Option<String> {
            Some("CodeA".to_string())
        }
    }

    struct CodeB;
    impl Code for CodeB {
        fn ident(&self) -> &'static str {
            "CodeB"
        }

        fn message(&self) -> String {
            "CodeB".to_string()
        }

        fn label_message(&self) -> String {
            "CodeB".to_string()
        }

        fn help(&self) -> Option<String> {
            Some("CodeB".to_string())
        }
    }

    struct LintA;
    impl Lint<()> for LintA {
        fn ident(&self) -> &'static str {
            "LintA"
        }

        fn description(&self) -> &'static str {
            "LintA"
        }

        fn documentation(&self) -> &'static str {
            "LintA"
        }

        fn default_config(&self) -> LintConfig {
            LintConfig::fatal()
        }

        fn minimum_severity(&self) -> Severity {
            Severity::Error
        }

        fn runners(&self) -> Vec<Box<dyn AnyLintRunner<()>>> {
            vec![Box::new(LintARunner)]
        }
    }

    struct LintARunner;
    impl LintRunner<()> for LintARunner {
        type Target = TypeA;

        fn run(
            &self,
            _project: Option<&ProjectConfig>,
            _config: &LintConfig,
            _processed: Option<&Processed>,
            _runtime: &RuntimeArguments,
            _target: &TypeA,
            _data: &(),
        ) -> Codes {
            vec![Arc::new(CodeA)]
        }
    }

    struct LintB;
    impl Lint<()> for LintB {
        fn ident(&self) -> &'static str {
            "LintB"
        }

        fn description(&self) -> &'static str {
            "LintB"
        }

        fn documentation(&self) -> &'static str {
            "LintB"
        }

        fn default_config(&self) -> LintConfig {
            LintConfig::fatal()
        }

        fn minimum_severity(&self) -> Severity {
            Severity::Error
        }

        fn runners(&self) -> Vec<Box<dyn AnyLintRunner<()>>> {
            vec![Box::new(LintBRunner)]
        }
    }

    struct LintBRunner;
    impl LintRunner<()> for LintBRunner {
        type Target = TypeB;

        fn run(
            &self,
            _project: Option<&ProjectConfig>,
            _config: &LintConfig,
            _processed: Option<&Processed>,
            _runtime: &RuntimeArguments,
            _target: &TypeB,
            _data: &(),
        ) -> Codes {
            vec![Arc::new(CodeB)]
        }
    }

    #[test]
    fn lint_manager() {
        let mut manager = LintManager::new(HashMap::new(), RuntimeArguments::default());
        manager
            .extend(vec![Arc::new(Box::new(LintA)), Arc::new(Box::new(LintB))])
            .unwrap_or_else(|_| panic!("the lints are valid"));

        let target_a = TypeA;
        let target_b = TypeB;
        let target_c = TypeC;

        let codes = manager.run(&(), None, None, &target_a);
        assert_eq!(codes.len(), 1);
        assert_eq!(codes[0].ident(), "CodeA");

        let codes = manager.run(&(), None, None, &target_b);
        assert_eq!(codes.len(), 1);
        assert_eq!(codes[0].ident(), "CodeB");

        let codes = manager.run(&(), None, None, &target_c);
        assert_eq!(codes.len(), 0);
    }

    /// Disabled, and with a previous name
    struct LintRenamed;
    impl Lint<()> for LintRenamed {
        fn ident(&self) -> &'static str {
            "new_name"
        }
        fn aliases(&self) -> &'static [&'static str] {
            &["old_name"]
        }
        fn sort(&self) -> u32 {
            220
        }
        fn description(&self) -> &'static str {
            ""
        }
        fn documentation(&self) -> &'static str {
            ""
        }
        fn default_config(&self) -> LintConfig {
            LintConfig::warning().with_enabled(LintEnabled::Disabled)
        }
        fn runners(&self) -> Vec<Box<dyn AnyLintRunner<()>>> {
            vec![Box::new(LintARunner)]
        }
    }

    fn renamed_with_config(name: &str) -> LintManager<()> {
        let config = hemtt_common::config::LintConfigOverride::default();
        let mut manager = LintManager::new(
            HashMap::from([(name.to_string(), config)]),
            RuntimeArguments::default(),
        );
        manager
            .push(Arc::new(Box::new(LintRenamed)))
            .unwrap_or_else(|_| panic!("the lint is valid"));
        manager
    }

    #[test]
    fn previous_name_in_config() {
        for name in ["new_name", "old_name"] {
            let manager = renamed_with_config(name);
            assert!(manager.check_config_usage("sqf", "s").is_empty(), "{name}");
        }
    }

    #[test]
    fn unknown_config_suggests_lints() {
        for (name, help) in [
            ("s22", Some("did you mean `sqf.new_name`?")),
            ("new_nam", Some("did you mean `sqf.new_name`?")),
            ("something_else", None),
        ] {
            let codes = renamed_with_config(name).check_config_usage("sqf", "s");
            assert_eq!(codes.len(), 1, "{name}");
            assert_eq!(codes[0].help().as_deref(), help, "{name}");
        }
    }

    /// Reports the start of a file for a whole project
    struct ProjectRunner(crate::WorkspacePath);
    impl LintRunner<()> for ProjectRunner {
        type Target = Vec<Addon>;

        fn run(
            &self,
            _project: Option<&ProjectConfig>,
            _config: &LintConfig,
            _processed: Option<&Processed>,
            _runtime: &RuntimeArguments,
            _target: &Vec<Addon>,
            _data: &(),
        ) -> Codes {
            struct InFile(crate::WorkspacePath);
            impl Code for InFile {
                fn ident(&self) -> &'static str {
                    "InFile"
                }
                fn message(&self) -> String {
                    "InFile".to_string()
                }
                fn diagnostic(&self) -> Option<Diagnostic> {
                    let label = crate::reporting::Label::primary(self.0.clone(), 5..6);
                    Some(Diagnostic::from_code(self).with_label(label))
                }
            }
            vec![Arc::new(InFile(self.0.clone()))]
        }
    }
    struct ProjectLint(crate::WorkspacePath);
    impl Lint<()> for ProjectLint {
        fn ident(&self) -> &'static str {
            "project_lint"
        }
        fn description(&self) -> &'static str {
            ""
        }
        fn documentation(&self) -> &'static str {
            ""
        }
        fn default_config(&self) -> LintConfig {
            LintConfig::warning()
        }
        fn runners(&self) -> Vec<Box<dyn AnyLintRunner<()>>> {
            vec![Box::new(ProjectRunner(self.0.clone()))]
        }
    }

    #[test]
    fn suppressed_for_the_project() {
        use crate::position::{LineCol, Position};

        let file = crate::Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("workspace")
            .join("a.sqf")
            .expect("join");
        let mut manager =
            LintManager::new(HashMap::new(), RuntimeArguments::default()).with_group("sqf");
        manager
            .push(Arc::new(Box::new(ProjectLint(file.clone()))))
            .unwrap_or_else(|_| panic!("the lint is valid"));

        let found = |lint: &str, range: (usize, Option<usize>)| {
            let addon = Addon::test_addon();
            addon.build_data().add_suppressions(vec![Suppression {
                group: "sqf".to_string(),
                lint: lint.to_string(),
                token: Arc::new(Token::new(
                    crate::reporting::Symbol::from_word(lint),
                    Position::new(LineCol::default(), LineCol::default(), file.clone()),
                )),
                file: file.clone(),
                range,
            }]);
            manager.run(&(), None, None, &vec![addon]).len()
        };
        assert_eq!(found("project_lint", (0, None)), 0);
        assert_eq!(found("project_lint", (0, Some(5))), 1);
        assert_eq!(found("project_lint", (6, None)), 1);
        assert_eq!(found("other_lint", (0, None)), 1);
    }
}
