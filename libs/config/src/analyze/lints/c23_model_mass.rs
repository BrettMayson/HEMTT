use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{Config, Property, Value, analyze::LintData, models};

crate::analyze::lint!(LintC23ModelMass);

impl Lint<LintData> for LintC23ModelMass {
    fn ident(&self) -> &'static str {
        "model_mass"
    }

    fn sort(&self) -> u32 {
        230
    }

    fn description(&self) -> &'static str {
        "Reports on vehicles that use a model without mass"
    }

    fn documentation(&self) -> &'static str {
        r"### Explanation

The mass of an object is set in the Geometry LOD of its model. Without it, the object can't be simulated correctly, such as when it is pushed, dropped or slingloaded.

Only models used by a class in `CfgVehicles` are checked, as the mass isn't used for items. The model needs to be in the project, not binarized yet, and have a Geometry LOD that isn't empty.

In Object Builder, the mass is set in the Mass window while the Geometry LOD is selected.
"
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::help()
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
            if class.depth != 1 || !class.root.eq_ignore_ascii_case("CfgVehicles") {
                return;
            }
            for property in class.properties {
                let Property::Entry { name, value: Value::Str(model), .. } = property else {
                    continue;
                };
                if !name.as_str().eq_ignore_ascii_case("model") {
                    continue;
                }
                if let Some((path, info)) = models::find(model.value(), processed)
                    && info.mass.is_some_and(|mass| mass <= 0.0)
                {
                    codes.push(Arc::new(CodeC23ModelMass::new(
                        model.span().clone(),
                        path.filename(),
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
pub struct CodeC23ModelMass {
    span: Range<usize>,
    model: String,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeC23ModelMass {
    fn ident(&self) -> &'static str {
        "L-C23"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/config.html#model_mass")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        format!("`{}` has no mass", self.model)
    }

    fn label_message(&self) -> String {
        "no mass in the Geometry LOD".to_string()
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeC23ModelMass {
    #[must_use]
    fn new(span: Range<usize>, model: String, processed: &Processed, severity: Severity) -> Self {
        Self {
            span,
            model,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }

    fn generate_processed(mut self, processed: &Processed) -> Self {
        self.diagnostic = Diagnostic::from_code_processed(&self, self.span.clone(), processed);
        self
    }
}
