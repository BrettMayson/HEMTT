use hemtt_common::config::{LintConfig, ProjectConfig};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Codes, Processed},
};

use crate::{Class, Config, Property, Value, analyze::LintData};

crate::analyze::lint!(LintCollectCfgFunctions);

/// This lint provides data to the sqf lint `S29FunctionUndefined`
impl Lint<LintData> for LintCollectCfgFunctions {
    fn display(&self) -> bool {
        false
    }

    fn ident(&self) -> &'static str {
        "collect_cfgfunctions"
    }

    fn sort(&self) -> u32 {
        0
    }

    fn description(&self) -> &'static str {
        "collect_cfgfunctions"
    }

    fn documentation(&self) -> &'static str {
        r"This should not be visable"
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
        _config: &LintConfig,
        _processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Config,
        data: &LintData,
    ) -> Codes {
        let Some(Property::Class(Class::Local {
            properties: prefices_properties,
            ..
        })) = target
            .0
            .iter()
            .find(|p| p.name().value.eq_ignore_ascii_case("cfgfunctions"))
        else {
            return Vec::new();
        };
        for prefix in prefices_properties {
            let Property::Class(Class::Local {
                name: tag_name,
                properties: tag_properties,
                ..
            }) = prefix
            else {
                continue;
            };
            let mut prefix_real = tag_name.as_str();
            for p in tag_properties {
                let Property::Entry { name, value, .. } = p else {
                    continue;
                };
                if !name.as_str().eq_ignore_ascii_case("tag") {
                    continue;
                }
                let Value::Str(value) = value else {
                    continue;
                };
                prefix_real = value.value();
            }
            for p in tag_properties {
                let Property::Class(class) = p else { continue };
                let Class::Local {
                    properties: properties_category,
                    ..
                } = class
                else {
                    continue;
                };
                for function in properties_category {
                    let Property::Class(func_class) = function else {
                        continue;
                    };
                    let Some(class_name) = func_class.name() else {
                        continue;
                    };
                    let func_name = format!("{prefix_real}_fnc_{}", class_name.as_str());
                    let func_name_lower = func_name.to_lowercase();
                    let mut functions_defined =
                        data.functions_defined.lock().expect("mutex safety");
                    functions_defined.insert((func_name_lower, func_name.into()));
                }
            }
        }
        Vec::new()
    }
}
