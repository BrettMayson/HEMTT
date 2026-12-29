use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{Arc, OnceLock},
};

use hemtt_common::config::{LintConfig, LintEnabled, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    WorkspacePath,
    addons::{Addon, MentionedFunctions},
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Label, Processed, Severity},
};
use regex::Regex;

use super::s29_function_undefined::is_project_func;
use crate::analyze::LintData;

crate::analyze::lint!(LintS79FunctionUnused);

impl Lint<LintData> for LintS79FunctionUnused {
    fn ident(&self) -> &'static str {
        "function_unused"
    }
    fn sort(&self) -> u32 {
        790
    }
    fn description(&self) -> &'static str {
        "Reports functions of the project that nothing uses"
    }
    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **ignore**: Functions to ignore, `*` matches anything

```toml
[lints.sqf.function_unused]
options.ignore = [
    "myproject_api_fnc_*",
]
```

### Explanation

A function that nothing uses is still compiled every time the game starts. It may be left over, or the call to it may have been forgotten.

A function is used when its name is anywhere in the SQF files, configs, FSM files or missions of the project, also in a string, or in code that is only there in a debug build. Using it only in its own file doesn't count. Functions that the game runs itself, with `preInit`, `postInit` or `preStart` in `CfgFunctions`, are used too.

Functions that are there for other mods are not reported if their header has this line:

```sqf
 * Public: Yes
```

HEMTT can't see names that are put together while the game runs, like `format ["myproject_fnc_%1", _name]`.
"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::help().with_enabled(LintEnabled::Pedantic)
    }
    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

struct Runner;
impl LintRunner<LintData> for Runner {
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
        // `--just` would be missing what the other addons use
        let Some(project) = project.filter(|_| !runtime.is_just()) else {
            return Vec::new();
        };
        let ignore: Vec<glob::Pattern> = config
            .option("ignore")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|pattern| glob::Pattern::new(&pattern.as_str()?.to_lowercase()).ok())
            .collect();
        let mentions: Vec<MentionedFunctions> = target
            .iter()
            .flat_map(|addon| {
                let mentions = addon.build_data().functions_mentioned();
                let mentions = mentions.lock().expect("mentions lock is poisoned");
                mentions.clone()
            })
            .collect();
        let mut unused = Vec::new();
        for addon in target {
            let defined = addon.build_data().functions_defined();
            let defined = defined.lock().expect("functions lock is poisoned").clone();
            let folder = format!("/{}/", addon.folder().to_lowercase());
            // A file can be several functions, like an old name that is kept for other mods
            let mut files: HashMap<&WorkspacePath, (&MentionedFunctions, Vec<_>)> = HashMap::new();
            for (name, display) in defined {
                let file = mentions
                    .iter()
                    .filter(|mentioned| {
                        mentioned.file.as_str().to_lowercase().contains(&folder)
                            && is_file_of(&mentioned.file, &name)
                    })
                    // `tests/name.sqf` is not `functions/fnc_name.sqf`
                    .min_by_key(|mentioned| {
                        !mentioned.file.filename().to_lowercase().starts_with("fn")
                    });
                if let Some(own) = file {
                    files
                        .entry(&own.file)
                        .or_insert_with(|| (own, Vec::new()))
                        .1
                        .push((name, display));
                }
            }
            for (file, (own, names)) in files {
                let used = own.public
                    || names.iter().any(|(name, _)| {
                        !is_project_func(name, project)
                            || ignore.iter().any(|pattern| pattern.matches(name))
                            || mentions
                                .iter()
                                .any(|other| other.file != *file && other.names.contains(name))
                    });
                if !used && let Some((name, display)) = names.into_iter().min() {
                    unused.push((name, display, file.clone(), addon.name().to_lowercase()));
                }
            }
        }
        // Only worth it if there is something to report
        if !unused.is_empty() {
            let sources = mentions_in_sources(&unused[0].2);
            unused.retain(|(name, _, file, addon)| {
                !sources.iter().any(|source| source.uses(name, file, addon))
            });
        }
        unused.sort_by(|a, b| a.2.as_str().cmp(b.2.as_str()));
        unused
            .into_iter()
            .map(|(_, name, file, _)| {
                Arc::new(CodeS79FunctionUnused::new(name, file, config.severity())) as Arc<dyn Code>
            })
            .collect()
    }
}

/// If a file is where a function comes from, by its name
fn is_file_of(file: &WorkspacePath, function: &str) -> bool {
    let filename = file.filename().to_lowercase();
    let Some(stem) = filename.strip_suffix(".sqf") else {
        return false;
    };
    let stem = stem
        .strip_prefix("fnc_")
        .or_else(|| stem.strip_prefix("fn_"))
        .unwrap_or(stem);
    function
        .split_once("_fnc_")
        .is_some_and(|(_, name)| name == stem)
}

/// What the source of a file mentions, before preprocessing
///
/// Unlike [`MentionedFunctions`], this has what is behind an `#ifdef`, and files that HEMTT does
/// not check.
struct SourceMentions {
    file: WorkspacePath,
    names: HashSet<String>,
    /// The arguments of macros like `FUNC(name)` and `EFUNC(addon,name)`
    macros: HashSet<(Option<String>, String)>,
}

impl SourceMentions {
    fn uses(&self, function: &str, own: &WorkspacePath, addon: &str) -> bool {
        if self.file == *own {
            return false;
        }
        let Some((_, short)) = function.split_once("_fnc_") else {
            return false;
        };
        let has = |component: Option<&str>| {
            self.macros
                .contains(&(component.map(str::to_string), short.to_string()))
        };
        self.names.contains(function)
            || has(Some(addon))
            || (has(None)
                && self
                    .file
                    .as_str()
                    .to_lowercase()
                    .contains(&format!("/{addon}/")))
    }
}

fn mentions_in_sources(any: &WorkspacePath) -> Vec<SourceMentions> {
    static FUNCTION_MACRO: OnceLock<Regex> = OnceLock::new();
    let function_macro = FUNCTION_MACRO.get_or_init(|| {
        Regex::new(r"(?i)\w*FUNC\w*\(\s*(?:(\w+)\s*,\s*)?(\w+)\s*\)").expect("valid regex")
    });
    let Ok(files) = any.join("/").and_then(|root| root.walk_dir()) else {
        return Vec::new();
    };
    files
        .into_iter()
        .filter(|file| {
            file.extension().is_some_and(|extension| {
                ["sqf", "fsm", "ext", "sqm", "sqs", "hpp", "cpp", "inc"]
                    .contains(&extension.to_lowercase().as_str())
            }) && file.is_file().unwrap_or_default()
        })
        .filter_map(|file| {
            // binarized missions are not text
            let content = without_comments(&file.read_to_string().ok()?);
            let is_sqf = file
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("sqf"));
            Some(SourceMentions {
                // the names in SQF files are already known, here they are also definitions
                names: if is_sqf {
                    HashSet::new()
                } else {
                    MentionedFunctions::find(&content).collect()
                },
                macros: function_macro
                    .captures_iter(&content)
                    .map(|found| {
                        (
                            found.get(1).map(|addon| addon.as_str().to_lowercase()),
                            found[2].to_lowercase(),
                        )
                    })
                    .collect(),
                file,
            })
        })
        .collect()
}

fn without_comments(source: &str) -> String {
    static COMMENT: OnceLock<Regex> = OnceLock::new();
    COMMENT
        .get_or_init(|| Regex::new(r"(?s)//[^\n]*|/\*.*?\*/").expect("valid regex"))
        .replace_all(source, " ")
        .into_owned()
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS79FunctionUnused {
    name: Arc<str>,
    file: WorkspacePath,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS79FunctionUnused {
    fn ident(&self) -> &'static str {
        "L-S79"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#function_unused")
    }
    fn message(&self) -> String {
        format!("function `{}` is never used", self.name)
    }
    fn label_message(&self) -> String {
        "nothing uses this function".to_string()
    }
    fn help(&self) -> Option<String> {
        Some("if it is for other mods, add `Public: Yes` to its header".to_string())
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS79FunctionUnused {
    #[must_use]
    pub fn new(name: Arc<str>, file: WorkspacePath, severity: Severity) -> Self {
        let mut code = Self {
            name,
            file,
            severity,
            diagnostic: None,
        };
        code.diagnostic = Some(code.generate());
        code
    }

    fn generate(&self) -> Diagnostic {
        Diagnostic::from_code(self).with_label(
            Label::primary(self.file.clone(), self.name_in_file())
                .with_message(self.label_message()),
        )
    }

    /// The name of the function in its header, or else the first line
    fn name_in_file(&self) -> Range<usize> {
        let content = self.file.read_to_string().unwrap_or_default();
        content.find(&*self.name).map_or_else(
            || 0..content.lines().next().map_or(0, str::len),
            |start| start..start + self.name.len(),
        )
    }
}
