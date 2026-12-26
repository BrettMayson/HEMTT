use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use hemtt_common::{
    config::{LintConfig, ProjectConfig, RuntimeArguments},
    similar_values,
};
use hemtt_workspace::{
    addons::{Addon, ConfigDependencies, SourceSpan},
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Label, Processed, Severity, get_span_info},
};

use crate::{Class, Config, Item, Property, Value, analyze::LintData};

crate::analyze::lint!(LintC24RequiredAddons);

impl Lint<LintData> for LintC24RequiredAddons {
    fn ident(&self) -> &'static str {
        "required_addons"
    }

    fn sort(&self) -> u32 {
        240
    }

    fn description(&self) -> &'static str {
        "Reports on addons of the project that are missing from `requiredAddons[]`, do not exist, or require each other"
    }

    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **ignore**: Addons that are not in the project, even though they start with its prefix

```toml
[lints.config.required_addons]
options.ignore = [
    "abe_other_mod",
]
```

### Example

**Incorrect**
```hpp
class CfgPatches {
    class abe_fruit {
        requiredAddons[] = {"abe_main"};
    };
};
class CfgVehicles {
    class abe_crate; // from the addon `abe_boxes`
    class abe_fruit_crate: abe_crate {};
};
```

**Correct**
```hpp
class CfgPatches {
    class abe_fruit {
        requiredAddons[] = {"abe_main", "abe_boxes"};
    };
};
class CfgVehicles {
    class abe_crate;
    class abe_fruit_crate: abe_crate {};
};
```

### Explanation

The game uses `requiredAddons[]` to decide which addon is loaded first. If an addon uses a class of another one without requiring it, the class may not exist yet. Whether it works then depends on the names of the files.

An addon is also required when it is required by any of the required addons. A config in a subfolder can use the classes of the configs in the folders above it.

Only addons and classes that start with the prefix of the project are checked, such as `abe_`.
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(RunnerScan), Box::new(RunnerFinal)]
    }
}

struct RunnerScan;
impl LintRunner<LintData> for RunnerScan {
    type Target = Config;
    fn run(
        &self,
        project: Option<&ProjectConfig>,
        _config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Config,
        data: &LintData,
    ) -> Codes {
        let (Some(project), Some(processed)) = (project, processed) else {
            return Vec::new();
        };
        let dependencies = scan(target, &tag(project), processed);
        *data.dependencies.lock().expect("mutex safety") = dependencies;
        Vec::new()
    }
}

/// What the classes of the project start with, in lowercase
fn tag(project: &ProjectConfig) -> String {
    format!("{}_", project.prefix().to_lowercase())
}

fn scan(config: &Config, tag: &str, processed: &Processed) -> ConfigDependencies {
    let mut dependencies = ConfigDependencies::default();
    for root in &config.0 {
        let Property::Class(Class::Local {
            name: root,
            properties,
            ..
        }) = root
        else {
            continue;
        };
        let root = root.as_str().to_lowercase();
        for property in properties {
            let Property::Class(class) = property else {
                continue;
            };
            let Some(ident) = class.name() else {
                continue;
            };
            let name = ident.as_str().to_lowercase();
            if root == "cfgpatches" {
                if matches!(class, Class::Local { .. }) {
                    if dependencies.folder.is_none() {
                        dependencies.folder =
                            get_span_info(ident.span(), processed).map(|(path, _)| path.parent());
                    }
                    dependencies
                        .patches
                        .push((name, required(class, tag, processed)));
                }
            } else if name.starts_with(tag) {
                if matches!(class, Class::Local { .. }) {
                    dependencies.defined.insert((root.clone(), name));
                } else if let Some(span) = get_span_info(ident.span(), processed) {
                    dependencies.external.push(((root.clone(), name), span));
                }
            }
        }
    }
    dependencies
}

/// The addons in `requiredAddons[]` that start with the tag
fn required(patch: &Class, tag: &str, processed: &Processed) -> Vec<(String, SourceSpan)> {
    patch
        .properties()
        .iter()
        .filter_map(|property| match property {
            Property::Entry {
                name,
                value: Value::Array(array),
                ..
            } if name.as_str().eq_ignore_ascii_case("requiredAddons") => Some(array.items()),
            _ => None,
        })
        .flatten()
        .filter_map(|item| match item {
            Item::Str(addon) => Some(addon),
            _ => None,
        })
        .filter_map(|addon| {
            let name = addon.value().to_lowercase();
            if !name.starts_with(tag) {
                return None;
            }
            get_span_info(addon.span(), processed).map(|span| (name, span))
        })
        .collect()
}

/// Runner for finale during `pre_build`
struct RunnerFinal;
impl LintRunner<LintData> for RunnerFinal {
    type Target = Vec<Addon>;

    fn run(
        &self,
        project: Option<&ProjectConfig>,
        config: &LintConfig,
        _processed: Option<&Processed>,
        runtime: &RuntimeArguments,
        target: &Self::Target,
        _data: &LintData,
    ) -> Codes {
        // The other addons are not known with `--just`
        if runtime.is_just() {
            return Vec::new();
        }
        let Some(project) = project else {
            return Vec::new();
        };
        let mut configs: Vec<ConfigDependencies> = Vec::new();
        for addon in target {
            configs.extend(
                addon
                    .build_data()
                    .config_dependencies()
                    .lock()
                    .expect("not poisoned")
                    .iter()
                    .cloned(),
            );
        }
        // Addons can be left out of the config checks, so what they define is not known
        let mut ignored: HashSet<String> = target
            .iter()
            .map(|addon| addon.pbo_name(project.prefix()).to_lowercase())
            .collect();
        if let Some(toml::Value::Array(ignore)) = config.option("ignore") {
            ignored.extend(
                ignore
                    .iter()
                    .filter_map(|addon| addon.as_str().map(str::to_lowercase)),
            );
        }
        let mut codes = check(&configs, &ignored);
        codes.sort_by_key(|(_, (path, span))| (path.as_str().to_string(), span.start));
        codes
            .into_iter()
            .map(|(issue, span)| {
                Arc::new(CodeC24RequiredAddons::new(issue, span, config.severity()))
                    as Arc<dyn Code>
            })
            .collect()
    }
}

enum Issue {
    /// Does not exist in the project
    Unknown { addon: String, similar: Vec<String> },
    /// Uses classes from an addon that isn't required, with the first class and how many others
    Missing {
        class: String,
        addon: String,
        others: usize,
    },
    /// Requires itself through other addons
    Circular { chain: Vec<String> },
}

fn check(configs: &[ConfigDependencies], ignored: &HashSet<String>) -> Vec<(Issue, SourceSpan)> {
    let mut issues = Vec::new();
    // Sorted, so the same circle is always reported in the same place
    let mut patches: BTreeMap<&str, &Vec<(String, SourceSpan)>> = BTreeMap::new();
    for (name, required) in configs.iter().flat_map(|config| &config.patches) {
        patches.insert(name, required);
    }

    for (_, required) in configs.iter().flat_map(|config| &config.patches) {
        for (addon, span) in required {
            if !patches.contains_key(addon.as_str()) && !ignored.contains(addon) {
                let names: Vec<&str> = patches.keys().copied().collect();
                issues.push((
                    Issue::Unknown {
                        addon: addon.clone(),
                        similar: similar_values(addon, &names)
                            .into_iter()
                            .map(ToString::to_string)
                            .collect(),
                    },
                    span.clone(),
                ));
            }
        }
    }

    issues.extend(circles(&patches));

    let mut defined: HashMap<&(String, String), Vec<&ConfigDependencies>> = HashMap::new();
    for config in configs {
        for class in &config.defined {
            defined.entry(class).or_default().push(config);
        }
    }
    for config in configs {
        // Without `CfgPatches` it is included by another config, or isn't an addon
        if config.patches.is_empty() {
            continue;
        }
        // The config of a folder above is in the same PBO, and loaded before this one
        let above = configs.iter().filter(|other| is_above(other, config));
        let available = all_required(above.chain(std::iter::once(config)), &patches);
        let mut missing: BTreeMap<&str, (&str, &SourceSpan, usize)> = BTreeMap::new();
        for (class, span) in &config.external {
            let Some(sources) = defined.get(class) else {
                continue;
            };
            let mut addons = sources
                .iter()
                .flat_map(|config| &config.patches)
                .map(|(name, _)| name.as_str());
            let Some(first) = addons.clone().next() else {
                continue;
            };
            if addons.any(|addon| available.contains(addon)) {
                continue;
            }
            missing
                .entry(first)
                .and_modify(|(_, _, others)| *others += 1)
                .or_insert((&class.1, span, 0));
        }
        for (addon, (class, span, others)) in missing {
            issues.push((
                Issue::Missing {
                    class: class.to_string(),
                    addon: addon.to_string(),
                    others,
                },
                span.clone(),
            ));
        }
    }
    issues
}

/// Is the config in a folder that contains the folder of the other config
fn is_above(config: &ConfigDependencies, other: &ConfigDependencies) -> bool {
    match (&config.folder, &other.folder) {
        (Some(config), Some(other)) => other
            .as_str()
            .strip_prefix(config.as_str())
            .is_some_and(|rest| rest.starts_with('/')),
        _ => false,
    }
}

/// The addons of the configs, and every addon they require through any number of others
fn all_required<'a>(
    configs: impl Iterator<Item = &'a ConfigDependencies>,
    patches: &BTreeMap<&'a str, &'a Vec<(String, SourceSpan)>>,
) -> HashSet<&'a str> {
    let mut found = HashSet::new();
    let mut next: Vec<&str> = configs
        .flat_map(|config| &config.patches)
        .map(|(name, _)| name.as_str())
        .collect();
    while let Some(addon) = next.pop() {
        if found.insert(addon)
            && let Some(required) = patches.get(addon)
        {
            next.extend(required.iter().map(|(name, _)| name.as_str()));
        }
    }
    found
}

/// Addons that require each other, each circle is only returned once
fn circles(patches: &BTreeMap<&str, &Vec<(String, SourceSpan)>>) -> Vec<(Issue, SourceSpan)> {
    fn visit<'a>(
        addon: &'a str,
        patches: &BTreeMap<&'a str, &'a Vec<(String, SourceSpan)>>,
        chain: &mut Vec<&'a str>,
        done: &mut HashSet<&'a str>,
        issues: &mut Vec<(Issue, SourceSpan)>,
    ) {
        chain.push(addon);
        for (required, span) in patches.get(addon).into_iter().copied().flatten() {
            if let Some(start) = chain.iter().position(|name| name == required) {
                issues.push((
                    Issue::Circular {
                        chain: chain[start..]
                            .iter()
                            .chain(std::iter::once(&chain[start]))
                            .map(ToString::to_string)
                            .collect(),
                    },
                    span.clone(),
                ));
            } else if !done.contains(required.as_str()) {
                visit(required, patches, chain, done, issues);
            }
        }
        chain.pop();
        done.insert(addon);
    }
    let mut issues = Vec::new();
    let mut done = HashSet::new();
    for addon in patches.keys() {
        if !done.contains(addon) {
            visit(addon, patches, &mut Vec::new(), &mut done, &mut issues);
        }
    }
    issues
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeC24RequiredAddons {
    issue: Issue,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeC24RequiredAddons {
    fn ident(&self) -> &'static str {
        "L-C24"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/config.html#required_addons")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        match &self.issue {
            Issue::Unknown { addon, .. } => {
                format!("required addon `{addon}` does not exist in the project")
            }
            Issue::Missing { class, addon, .. } => {
                format!("`{class}` is from `{addon}`, which is not a required addon")
            }
            Issue::Circular { .. } => "addons require each other".to_string(),
        }
    }

    fn label_message(&self) -> String {
        match &self.issue {
            Issue::Unknown { .. } => "unknown addon".to_string(),
            Issue::Missing { .. } => "may not be loaded yet".to_string(),
            Issue::Circular { .. } => "requires itself".to_string(),
        }
    }

    fn note(&self) -> Option<String> {
        match &self.issue {
            Issue::Circular { chain } => Some(chain.join(" -> ")),
            Issue::Missing { others: 1, .. } => {
                Some("1 other class is from the same addon".to_string())
            }
            Issue::Missing { others, .. } if *others > 1 => {
                Some(format!("{others} other classes are from the same addon"))
            }
            _ => None,
        }
    }

    fn help(&self) -> Option<String> {
        match &self.issue {
            Issue::Unknown { similar, .. } if !similar.is_empty() => {
                Some(format!("did you mean `{}`?", similar.join("`, `")))
            }
            Issue::Missing { addon, .. } => Some(format!("add `{addon}` to `requiredAddons[]`")),
            _ => None,
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeC24RequiredAddons {
    #[must_use]
    fn new(issue: Issue, (path, span): SourceSpan, severity: Severity) -> Self {
        let mut code = Self {
            issue,
            severity,
            diagnostic: None,
        };
        code.diagnostic = Some(
            Diagnostic::from_code(&code)
                .with_label(Label::primary(path, span).with_message(code.label_message())),
        );
        code
    }
}
