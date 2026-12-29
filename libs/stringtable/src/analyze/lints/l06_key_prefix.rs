use std::{collections::HashSet, sync::Arc};

use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    position::Position,
    reporting::{Code, Codes, Diagnostic, Label, Severity},
};
use regex::Regex;

use crate::{Package, Project, analyze::LintData};

/// Files with more wrong keys get a single code, with a label for this many of them
const MAX_KEYS: usize = 3;

crate::analyze::lint!(LintL06KeyPrefix);

impl Lint<LintData> for LintL06KeyPrefix {
    fn ident(&self) -> &'static str {
        "key_prefix"
    }
    fn sort(&self) -> u32 {
        60
    }
    fn description(&self) -> &'static str {
        "Checks that the IDs of stringtable keys start with `STR_`"
    }
    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **ignore**: Array of stringtable keys to ignore, case insensitive, `*` matches any characters

```toml
[lints.stringtables.key_prefix]
options.ignore = [
    "myproject_mystring",
    "myproject_debug_*",
]
```

### Example

**Incorrect**
```xml
<Key ID="MyProject_Hello">
    <English>Hello</English>
</Key>
```

**Correct**
```xml
<Key ID="STR_MyProject_Hello">
    <English>Hello</English>
</Key>
```

### Explanation

The IDs of stringtable keys should start with `STR_`, in upper or lower case. Configs only look up text that starts with [`$STR`](https://community.bistudio.com/wiki/Stringtable.xml), so a key without the prefix can't be used there.
"#
    }
    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }
    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

pub struct Runner;
impl LintRunner<LintData> for Runner {
    type Target = Project;
    fn run(
        &self,
        _project: Option<&hemtt_common::config::ProjectConfig>,
        config: &hemtt_common::config::LintConfig,
        _processed: Option<&hemtt_workspace::reporting::Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Project,
        _data: &LintData,
    ) -> Codes {
        let mut ids = Vec::new();
        for package in target.packages() {
            check_package(package, &mut ids);
        }
        if let Some(toml::Value::Array(ignore)) = config.option("ignore") {
            let ignore = ignore
                .iter()
                .filter_map(|i| ignore_regex(i.as_str()?))
                .collect::<Vec<_>>();
            ids.retain(|id| !ignore.iter().any(|re| re.is_match(id)));
        }
        if ids.is_empty() {
            return Vec::new();
        }
        let keys = locate(&ids, target);
        let path = target.path().to_string();
        if keys.len() <= MAX_KEYS {
            keys.into_iter()
                .map(|key| {
                    Arc::new(CodeStringtableKeyPrefix::new(
                        path.clone(),
                        vec![key],
                        config.severity(),
                    )) as Arc<dyn Code>
                })
                .collect()
        } else {
            vec![Arc::new(CodeStringtableKeyPrefix::new(
                path,
                keys,
                config.severity(),
            ))]
        }
    }
}

/// Collect the IDs without the prefix, containers can be nested
fn check_package<'a>(package: &'a Package, ids: &mut Vec<&'a str>) {
    ids.extend(
        package
            .keys()
            .iter()
            .map(crate::Key::id)
            .filter(|id| !has_prefix(id)),
    );
    for container in package.containers() {
        check_package(container, ids);
    }
}

fn has_prefix(id: &str) -> bool {
    id.get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("str_"))
}

fn ignore_regex(pattern: &str) -> Option<Regex> {
    let pattern = regex::escape(pattern).replace(r"\*", ".*");
    Regex::new(&format!("(?i)^{pattern}$")).ok()
}

/// Where the keys are, in the order of the file
fn locate(ids: &[&str], project: &Project) -> Vec<WrongKey> {
    // `Project::keys` also has the positions of keys that are commented out
    let comments = Regex::new(r"(?s)<!--.*?-->")
        .expect("Failed to compile regex")
        .find_iter(project.source())
        .map(|comment| comment.range())
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    let mut keys = Vec::new();
    for id in ids {
        let lower = id.to_lowercase();
        // The positions are of every key with the same ID
        if !seen.insert(lower.clone()) {
            continue;
        }
        let positions = project
            .keys()
            .get(&lower)
            .into_iter()
            .flatten()
            .filter(|position| {
                !comments
                    .iter()
                    .any(|c| c.contains(&position.start().offset()))
            })
            .collect::<Vec<_>>();
        if positions.is_empty() {
            keys.push(WrongKey {
                id: (*id).to_string(),
                position: None,
            });
        }
        for position in positions {
            keys.push(WrongKey {
                id: project.source()[position.span()].to_string(),
                position: Some(position.clone()),
            });
        }
    }
    keys.sort_by_key(|key| {
        key.position
            .as_ref()
            .map_or(usize::MAX, |position| position.start().offset())
    });
    keys
}

pub struct WrongKey {
    id: String,
    /// Not known if the ID is written in an unusual way
    position: Option<Position>,
}

impl WrongKey {
    /// The ID with the prefix. `$` is only for using a key, it is not in the ID.
    fn corrected(&self) -> String {
        let id = self.id.trim().trim_start_matches('$');
        if has_prefix(id) {
            id.to_string()
        } else {
            format!("STR_{id}")
        }
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeStringtableKeyPrefix {
    path: String,
    /// Never empty
    keys: Vec<WrongKey>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeStringtableKeyPrefix {
    fn ident(&self) -> &'static str {
        "L-L06"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/stringtables.html#key_prefix")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        if let [key] = self.keys.as_slice() {
            format!("Stringtable key `{}` does not start with `STR_`", key.id)
        } else {
            format!(
                "Stringtable at `{}` has {} keys that do not start with `STR_`",
                self.path,
                self.keys.len()
            )
        }
    }
    fn label_message(&self) -> String {
        "missing the `STR_` prefix".to_string()
    }
    fn note(&self) -> Option<String> {
        match self.keys.as_slice() {
            // Without a label nothing else has the path
            [key] => key
                .position
                .is_none()
                .then(|| format!("The key is in `{}`", self.path)),
            keys => Some(format!(
                "Only the first {MAX_KEYS} of {} keys are shown",
                keys.len()
            )),
        }
    }
    fn help(&self) -> Option<String> {
        (self.keys.len() > 1).then(|| {
            format!(
                "Add the prefix to the ID of each key, e.g., `{}`",
                self.keys[0].corrected()
            )
        })
    }
    fn suggestion(&self) -> Option<String> {
        if let [key] = self.keys.as_slice() {
            Some(key.corrected())
        } else {
            None
        }
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeStringtableKeyPrefix {
    #[must_use]
    pub fn new(path: String, keys: Vec<WrongKey>, severity: Severity) -> Self {
        Self {
            path,
            keys,
            severity,
            diagnostic: None,
        }
        .generate_processed()
    }

    fn generate_processed(mut self) -> Self {
        let labels = self
            .keys
            .iter()
            .take(MAX_KEYS)
            .filter_map(|key| key.position.as_ref())
            .map(|position| {
                Label::primary(position.path().clone(), position.span())
                    .with_message(self.label_message())
            })
            .collect();
        self.diagnostic = Some(Diagnostic::from_code(&self).with_labels(labels));
        self
    }
}
