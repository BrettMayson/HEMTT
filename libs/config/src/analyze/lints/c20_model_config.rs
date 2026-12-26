use std::{collections::HashSet, ops::Range, sync::Arc};

use hemtt_common::{
    config::{LintConfig, PreprocessorOptions, ProjectConfig},
    similar_values,
};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{
    Class, Config, Item, Property, Value,
    analyze::LintData,
    files::is_model_config,
    model_config::{self, Bones, OWN},
    resolved::Resolved,
};

crate::analyze::lint!(LintC20ModelConfig);

impl Lint<LintData> for LintC20ModelConfig {
    fn ident(&self) -> &'static str {
        "model_config"
    }

    fn sort(&self) -> u32 {
        200
    }

    fn description(&self) -> &'static str {
        "Reports on skeletons and bones that do not exist in a `model.cfg`"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```hpp
class CfgSkeletons {
    class MySkeleton {
        isDiscrete = 1;
        skeletonInherit = "";
        skeletonBones[] = {
            "door", "",
            "handle", "dor" // the parent is not a bone
        };
    };
};
class CfgModels {
    class my_model {
        skeletonName = "MySkeleton";
        class Animations {
            class open {
                type = "rotation";
                source = "user";
                selection = "doors"; // not a bone
            };
        };
    };
};
```

**Correct**
```hpp
class CfgSkeletons {
    class MySkeleton {
        isDiscrete = 1;
        skeletonInherit = "";
        skeletonBones[] = {
            "door", "",
            "handle", "door"
        };
    };
};
class CfgModels {
    class my_model {
        skeletonName = "MySkeleton";
        class Animations {
            class open {
                type = "rotation";
                source = "user";
                selection = "door";
            };
        };
    };
};
```

### Explanation

Animations only work for selections that are a bone of the skeleton of the model. Mistakes are not reported when the model is binarized, the animation will just not work in the game.

The `model.cfg` files in the parent folders are used too, the same way as when the model is binarized. Nothing is reported when part of a class is not known, because it inherits from a class that is not in any of these files.
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

struct Runner;
impl LintRunner<LintData> for Runner {
    type Target = Config;
    fn run(
        &self,
        project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Config,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Some(path) = processed.sources().first().map(|(path, _)| path) else {
            return Vec::new();
        };
        if !is_model_config(path) {
            return Vec::new();
        }
        let default = PreprocessorOptions::default();
        let options = project.map_or(&default, ProjectConfig::preprocessor);
        let Some(resolved) = model_config::load(&path.parent(), Some(target), options) else {
            return Vec::new();
        };
        let mut issues = Vec::new();
        check_skeletons(target, &resolved, &mut issues);
        check_models(target, &resolved, &mut issues);
        issues.sort_by_key(|(_, span)| span.start);
        // An inherited animation is checked for every class that inherits it
        let mut seen = HashSet::new();
        issues
            .into_iter()
            .filter(|(_, span)| seen.insert((span.start, span.end)))
            .map(|(issue, span)| {
                Arc::new(CodeC20ModelConfig::new(
                    span,
                    issue,
                    processed,
                    config.severity(),
                )) as Arc<dyn Code>
            })
            .collect()
    }
}

enum Issue {
    OddBones,
    UnknownParent { name: String, similar: Vec<String> },
    UnknownSkeleton { name: String, similar: Vec<String> },
    NotABone { name: String, similar: Vec<String> },
}

type Issues = Vec<(Issue, Range<usize>)>;

/// The classes in a class at the root of the config
fn children<'a>(config: &'a Config, name: &str) -> impl Iterator<Item = &'a Class> {
    let name = name.to_string();
    config
        .0
        .iter()
        .filter_map(move |property| match property {
            Property::Class(class)
                if class
                    .name()
                    .is_some_and(|n| n.as_str().eq_ignore_ascii_case(&name)) =>
            {
                Some(class.properties())
            }
            _ => None,
        })
        .flatten()
        .filter_map(|property| match property {
            Property::Class(class @ Class::Local { .. }) => Some(class),
            _ => None,
        })
}

fn similar(name: &str, names: impl Iterator<Item = String>) -> Vec<String> {
    let mut names: Vec<String> = names.collect();
    names.sort();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    similar_values(&name.to_ascii_lowercase(), &names)
        .into_iter()
        .map(ToString::to_string)
        .collect()
}

fn check_skeletons(config: &Config, resolved: &Resolved, issues: &mut Issues) {
    let Some(skeletons) = resolved.class("CfgSkeletons") else {
        return;
    };
    for class in children(config, "CfgSkeletons") {
        let Some(name) = class.name() else {
            continue;
        };
        for property in class.properties() {
            let Property::Entry {
                name: key, value, ..
            } = property
            else {
                continue;
            };
            match value {
                Value::Str(inherit) if key.as_str().eq_ignore_ascii_case("skeletonInherit") => {
                    check_skeleton_name(inherit.value(), inherit.span(), skeletons, issues);
                }
                Value::Array(array) if key.as_str().eq_ignore_ascii_case("skeletonBones") => {
                    if array.expand() || array.items().iter().any(|i| !matches!(i, Item::Str(_))) {
                        continue;
                    }
                    if array.items().len() % 2 == 1 {
                        issues.push((Issue::OddBones, key.span().clone()));
                        continue;
                    }
                    let Some(bones) = Bones::of(skeletons, name.as_str()) else {
                        continue;
                    };
                    for pair in array.items().chunks(2) {
                        let Item::Str(parent) = &pair[1] else {
                            continue;
                        };
                        if !parent.value().is_empty() && !bones.contains(parent.value()) {
                            issues.push((
                                Issue::UnknownParent {
                                    name: parent.value().to_string(),
                                    similar: similar(parent.value(), bones.bones.keys().cloned()),
                                },
                                parent.span().clone(),
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn check_skeleton_name(name: &str, span: &Range<usize>, skeletons: &Resolved, issues: &mut Issues) {
    if name.is_empty() || skeletons.unknown || skeletons.class(name).is_some() {
        return;
    }
    issues.push((
        Issue::UnknownSkeleton {
            name: name.to_string(),
            similar: similar(name, skeletons.classes().map(|(name, _)| name.to_string())),
        },
        span.clone(),
    ));
}

fn check_models(config: &Config, resolved: &Resolved, issues: &mut Issues) {
    let Some(models) = resolved.class("CfgModels") else {
        return;
    };
    let none = Resolved::default();
    let skeletons = resolved.class("CfgSkeletons").unwrap_or(&none);
    for class in children(config, "CfgModels") {
        let Some(model) = class.name().and_then(|name| models.class(name.as_str())) else {
            continue;
        };
        let Some((skeleton, layer)) = model.string("skeletonName") else {
            continue;
        };
        if layer == OWN {
            check_skeleton_name(skeleton.value(), skeleton.span(), skeletons, issues);
        }
        if skeleton.value().is_empty() {
            continue;
        }
        let Some(bones) = Bones::of(skeletons, skeleton.value()) else {
            continue;
        };
        let Some(animations) = model.class("Animations") else {
            continue;
        };
        for (_, animation) in animations.classes() {
            let Some((selection, layer)) = animation.string("selection") else {
                continue;
            };
            if layer == OWN && !selection.value().is_empty() && !bones.contains(selection.value()) {
                issues.push((
                    Issue::NotABone {
                        name: selection.value().to_string(),
                        similar: similar(selection.value(), bones.bones.keys().cloned()),
                    },
                    selection.span().clone(),
                ));
            }
        }
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeC20ModelConfig {
    span: Range<usize>,
    issue: Issue,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeC20ModelConfig {
    fn ident(&self) -> &'static str {
        "L-C20"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/config.html#model_config")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        match &self.issue {
            Issue::OddBones => "bone without a parent".to_string(),
            Issue::UnknownParent { name, .. } => format!("parent bone `{name}` does not exist"),
            Issue::UnknownSkeleton { name, .. } => format!("skeleton `{name}` does not exist"),
            Issue::NotABone { name, .. } => {
                format!("animated selection `{name}` is not a bone of the skeleton")
            }
        }
    }

    fn label_message(&self) -> String {
        match &self.issue {
            Issue::OddBones => "has an odd number of values".to_string(),
            Issue::UnknownParent { .. } | Issue::NotABone { .. } => "not a bone".to_string(),
            Issue::UnknownSkeleton { .. } => "not in `CfgSkeletons`".to_string(),
        }
    }

    fn note(&self) -> Option<String> {
        match &self.issue {
            Issue::OddBones => {
                Some("bones are pairs of a name and a parent, which can be empty".to_string())
            }
            Issue::NotABone { .. } => {
                Some("the animation will not do anything in the game".to_string())
            }
            Issue::UnknownParent { .. } | Issue::UnknownSkeleton { .. } => None,
        }
    }

    fn help(&self) -> Option<String> {
        match &self.issue {
            Issue::UnknownParent { similar, .. }
            | Issue::UnknownSkeleton { similar, .. }
            | Issue::NotABone { similar, .. }
                if !similar.is_empty() =>
            {
                Some(format!("did you mean `{}`?", similar.join("`, `")))
            }
            _ => None,
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeC20ModelConfig {
    #[must_use]
    fn new(span: Range<usize>, issue: Issue, processed: &Processed, severity: Severity) -> Self {
        Self {
            span,
            issue,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeC20ModelConfig);
