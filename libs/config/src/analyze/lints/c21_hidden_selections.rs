use std::{collections::HashSet, ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, PreprocessorOptions, ProjectConfig};
use hemtt_workspace::{
    WorkspacePath,
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{Config, analyze::LintData, model_config, models};

crate::analyze::lint!(LintC21HiddenSelections);

impl Lint<LintData> for LintC21HiddenSelections {
    fn ident(&self) -> &'static str {
        "hidden_selections"
    }

    fn sort(&self) -> u32 {
        210
    }

    fn description(&self) -> &'static str {
        "Reports on `hiddenSelections` that do not exist in the model, or are not a section"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```hpp
// config.cpp
class CfgVehicles {
    class MyBox: ThingX {
        model = "\z\abe\addons\main\data\box.p3d";
        hiddenSelections[] = {"camo", "camo2"};
    };
};
```
```hpp
// data/model.cfg
class CfgModels {
    class box {
        sections[] = {"camo"};
    };
};
```

**Correct**
```hpp
// data/model.cfg
class CfgModels {
    class box {
        sections[] = {"camo", "camo2"};
    };
};
```

### Explanation

The texture of a hidden selection can only be changed when the selection exists in the model, and it is in the `sections[]` of the model in its `model.cfg`. The game does not report it when it can't be changed.

Only models in the project that are not binarized yet can be checked.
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
        let default = PreprocessorOptions::default();
        let options = project.map_or(&default, ProjectConfig::preprocessor);
        let mut codes: Codes = Vec::new();
        let mut seen = HashSet::new();
        models::visit(target, &mut |class| {
            if !class.defines("hiddenSelections") && !class.defines_model() {
                return;
            }
            let Some((model, _)) = class.model() else {
                return;
            };
            let Some((selections, _)) = class.resolved.strings("hiddenSelections") else {
                return;
            };
            if selections
                .iter()
                .all(|selection| selection.value().is_empty())
            {
                return;
            }
            let Some((path, info)) = models::find(model.value(), processed) else {
                return;
            };
            if info.empty {
                return;
            }
            let sections = Sections::of(&path, options);
            for selection in selections {
                let name = selection.value();
                if name.is_empty() {
                    continue;
                }
                let issue = if !info.selections.contains(&name.to_ascii_lowercase()) {
                    Issue::NotInModel
                } else if sections.is_missing(name) {
                    Issue::NotASection
                } else {
                    continue;
                };
                let span = selection.span().clone();
                if !seen.insert((span.start, path.clone())) {
                    continue;
                }
                codes.push(Arc::new(CodeC21HiddenSelections::new(
                    span,
                    issue,
                    name.to_string(),
                    path.filename(),
                    match issue {
                        Issue::NotInModel => models::similar(name, &info.selections),
                        Issue::NotASection => Vec::new(),
                    },
                    processed,
                    config.severity(),
                )));
            }
        });
        codes
    }
}

#[derive(Clone, Copy)]
enum Issue {
    NotInModel,
    NotASection,
}

/// The `sections[]` of a model
enum Sections {
    Known(HashSet<String>),
    Unknown,
}

impl Sections {
    fn of(model: &WorkspacePath, options: &PreprocessorOptions) -> Self {
        let filename = model.filename();
        let name = filename
            .rsplit_once('.')
            .map_or(filename.as_str(), |(name, _)| name);
        let folder = model.parent();
        if models::has_other_config(&folder, name) {
            return Self::Unknown;
        }
        let Some(config) = model_config::load(&folder, None, options) else {
            return Self::Unknown;
        };
        let Some(models) = config.class("CfgModels") else {
            return Self::Unknown;
        };
        let mut known = HashSet::new();
        let mut visited = HashSet::new();
        let mut next = name.to_ascii_lowercase();
        while !next.is_empty() && visited.insert(next.clone()) {
            let Some(class) = models.class(&next) else {
                // Without a class there are no sections
                return if visited.len() == 1 {
                    Self::Known(known)
                } else {
                    Self::Unknown
                };
            };
            if class.unknown {
                return Self::Unknown;
            }
            if class.value("sections").is_some() {
                let Some((sections, _)) = class.strings("sections") else {
                    return Self::Unknown;
                };
                known.extend(sections.iter().map(|s| s.value().to_ascii_lowercase()));
            }
            next = class
                .string("sectionsInherit")
                .map_or_else(String::new, |(inherit, _)| {
                    inherit.value().to_ascii_lowercase()
                });
        }
        Self::Known(known)
    }

    fn is_missing(&self, name: &str) -> bool {
        match self {
            Self::Known(known) => !known.contains(&name.to_ascii_lowercase()),
            Self::Unknown => false,
        }
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeC21HiddenSelections {
    span: Range<usize>,
    issue: Issue,
    name: String,
    model: String,
    similar: Vec<String>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeC21HiddenSelections {
    fn ident(&self) -> &'static str {
        "L-C21"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/config.html#hidden_selections")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        match self.issue {
            Issue::NotInModel => {
                format!(
                    "hidden selection `{}` does not exist in `{}`",
                    self.name, self.model
                )
            }
            Issue::NotASection => {
                format!(
                    "hidden selection `{}` is not a section of `{}`",
                    self.name, self.model
                )
            }
        }
    }

    fn label_message(&self) -> String {
        match self.issue {
            Issue::NotInModel => "not in the model".to_string(),
            Issue::NotASection => "not in `sections[]`".to_string(),
        }
    }

    fn note(&self) -> Option<String> {
        match self.issue {
            Issue::NotInModel => None,
            Issue::NotASection => Some(
                "its texture can't be changed, add it to `sections[]` of the model in `model.cfg`"
                    .to_string(),
            ),
        }
    }

    fn help(&self) -> Option<String> {
        if self.similar.is_empty() {
            None
        } else {
            Some(format!("did you mean `{}`?", self.similar.join("`, `")))
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeC21HiddenSelections {
    #[must_use]
    fn new(
        span: Range<usize>,
        issue: Issue,
        name: String,
        model: String,
        similar: Vec<String>,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            issue,
            name,
            model,
            similar,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeC21HiddenSelections);
