use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{Config, Item, Property, Str, Value, analyze::LintData, models};

crate::analyze::lint!(LintC22MemoryPoints);

impl Lint<LintData> for LintC22MemoryPoints {
    fn ident(&self) -> &'static str {
        "memory_points"
    }

    fn sort(&self) -> u32 {
        220
    }

    fn description(&self) -> &'static str {
        "Reports on memory points that do not exist in the model"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```hpp
class CfgVehicles {
    class MyCar: Car_F {
        model = "\z\abe\addons\main\data\car.p3d";
        memoryPointsGetInDriver = "pos drver"; // a typo, the point in the model is "pos driver"
    };
};
```

**Correct**
```hpp
class CfgVehicles {
    class MyCar: Car_F {
        model = "\z\abe\addons\main\data\car.p3d";
        memoryPointsGetInDriver = "pos driver";
    };
};
```

### Explanation

Properties that start with `memoryPoint` use a named selection in the Memory LOD of the model. When it doesn't exist, the center of the model is used in most cases.

Properties inside the class of a vehicle, such as those of its turrets, are checked with the model of the vehicle. Only models in the project that are not binarized yet can be checked.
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
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Config,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let mut codes: Codes = Vec::new();
        models::visit(target, &mut |class| {
            for property in class.properties {
                let Property::Entry { name, value, .. } = property else {
                    continue;
                };
                if !name
                    .as_str()
                    .to_ascii_lowercase()
                    .starts_with("memorypoint")
                {
                    continue;
                }
                let points: Vec<&Str> = match value {
                    Value::Str(point) => vec![point],
                    Value::Array(points) => points
                        .items()
                        .iter()
                        .filter_map(|item| match item {
                            Item::Str(point) => Some(point),
                            _ => None,
                        })
                        .collect(),
                    _ => continue,
                };
                let Some(model) = class.model_or_outer() else {
                    continue;
                };
                let Some((path, info)) = models::find(model.value(), processed) else {
                    continue;
                };
                let Some(memory) = &info.memory else {
                    continue;
                };
                for point in points {
                    if point.value().is_empty()
                        || memory.contains(&point.value().to_ascii_lowercase())
                    {
                        continue;
                    }
                    codes.push(Arc::new(CodeC22MemoryPoints::new(
                        point.span().clone(),
                        point.value().to_string(),
                        path.filename(),
                        models::similar(point.value(), memory),
                        processed,
                        config.severity(),
                    )));
                }
            }
        });
        codes
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeC22MemoryPoints {
    span: Range<usize>,
    name: String,
    model: String,
    similar: Vec<String>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeC22MemoryPoints {
    fn ident(&self) -> &'static str {
        "L-C22"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/config.html#memory_points")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        format!(
            "memory point `{}` does not exist in `{}`",
            self.name, self.model
        )
    }

    fn label_message(&self) -> String {
        "not in the Memory LOD".to_string()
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

impl CodeC22MemoryPoints {
    #[must_use]
    fn new(
        span: Range<usize>,
        name: String,
        model: String,
        similar: Vec<String>,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            name,
            model,
            similar,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeC22MemoryPoints);
