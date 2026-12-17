use std::{collections::BTreeMap, ops::Range, sync::Arc};

use arma3_wiki::stringtables::Stringtables;
use hemtt_common::{
    config::{LintConfig, ProjectConfig},
    similar_values,
};
use hemtt_workspace::{
    WorkspacePath,
    addons::Addon,
    lint::{AnyLintRunner, Lint, LintRunner},
    position::Position,
    reporting::{Code, Codes, Diagnostic, Label, Processed, Severity},
};

use crate::analyze::LintData;

crate::analyze::lint!(LintS65GameStringUnknown);

/// Uses the strings found by the `collect_stringtables` lints, in SQF and config
impl Lint<LintData> for LintS65GameStringUnknown {
    fn ident(&self) -> &'static str {
        "game_string_unknown"
    }

    fn sort(&self) -> u32 {
        650
    }

    fn description(&self) -> &'static str {
        "Checks that the game has the `STR_A3_` and `STR_3DEN_` strings that are used"
    }

    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **ignore**: Strings to ignore, in any case

```toml
[lints.sqf.game_string_unknown]
options.ignore = [
    "STR_A3_my_string",
]
```

### Example

**Incorrect**
```sqf
hint localize "STR_A3_Radio_Bravo";
```

**Correct**
```sqf
hint localize "STR_A3_Radio_B";
```

### Explanation

A string that doesn't exist is shown as an empty text. Strings used in SQF and in config are both checked.

This needs the game's strings, which are downloaded with the wiki. It is skipped when they could not be downloaded."#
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
    type Target = Vec<Addon>;

    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        _processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Self::Target,
        data: &LintData,
    ) -> Codes {
        let ignore: Vec<String> = match config.option("ignore") {
            Some(toml::Value::Array(ignore)) => ignore
                .iter()
                .filter_map(|i| Some(i.as_str()?.to_lowercase()))
                .collect(),
            _ => Vec::new(),
        };
        check(target, &ignore, config.severity(), || {
            data.database.wiki().stringtables()
        })
    }
}

/// Report the strings used in `addons` that `game` doesn't have. Getting the
/// game's strings takes a moment, so it is only done when some are used.
///
/// # Panics
/// If the localizations mutex of an addon is poisoned
pub fn check<'a>(
    addons: &[Addon],
    ignore: &[String],
    severity: Severity,
    game: impl FnOnce() -> &'a Stringtables,
) -> Codes {
    let mut used: BTreeMap<String, Vec<Position>> = BTreeMap::new();
    for addon in addons {
        let build_data = addon.build_data();
        let localizations = build_data.localizations();
        for (key, position) in localizations.lock().expect("mutex safety").iter() {
            if is_game_string(key) && !ignore.contains(key) {
                used.entry(key.clone()).or_default().push(position.clone());
            }
        }
    }
    if used.is_empty() {
        return Vec::new();
    }
    let game = game();
    if game.is_empty() {
        return Vec::new();
    }
    used.retain(|key, _| !game.contains(key));
    let Some(position) = used.values().flatten().next() else {
        return Vec::new();
    };
    let own = own_stringtables(addons, position.path());
    let known: Vec<&str> = game
        .iter()
        .map(|key| key.id.as_str())
        .filter(|id| is_game_string(&id.to_lowercase()))
        .collect();
    let mut codes: Codes = Vec::new();
    for (key, positions) in used {
        let written = format!("\"{key}\"");
        if own.iter().any(|table| table.contains(&written)) {
            continue;
        }
        let similar = similar_values(&key, &known)
            .into_iter()
            .map(ToString::to_string)
            .collect();
        codes.push(Arc::new(CodeS65GameStringUnknown::new(
            key, positions, similar, severity,
        )));
    }
    codes
}

/// If a lowercase key is one that only the game should have, and is complete:
/// `format ["str_a3_%1", _x]` and `"str_a3_" + _x` aren't.
fn is_game_string(key: &str) -> bool {
    (key.starts_with("str_a3_") || key.starts_with("str_3den_"))
        && !key.ends_with('_')
        && !key.contains('%')
}

/// The project's `stringtable.xml`s in lowercase, as it can add to or replace
/// the game's strings. `path` is any file in the project.
fn own_stringtables(addons: &[Addon], path: &WorkspacePath) -> Vec<String> {
    addons
        .iter()
        .filter_map(|addon| {
            path.join(format!("/{}/stringtable.xml", addon.folder()))
                .ok()?
                .read_to_string()
                .ok()
        })
        .map(|table| table.to_lowercase())
        .collect()
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS65GameStringUnknown {
    key: String,
    positions: Vec<Position>,
    similar: Vec<String>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS65GameStringUnknown {
    fn ident(&self) -> &'static str {
        "L-S65"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#game_string_unknown")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        format!("The game has no string `{}`", self.key)
    }

    fn label_message(&self) -> String {
        "unknown string".to_string()
    }

    fn note(&self) -> Option<String> {
        if self.positions.len() < 2 {
            return None;
        }
        Some(format!(
            "Used in:\n{}",
            self.positions
                .iter()
                .map(|p| format!("{}:{}:{}", p.path(), p.start().line(), p.start().column()))
                .collect::<Vec<_>>()
                .join("\n")
        ))
    }

    fn help(&self) -> Option<String> {
        (!self.similar.is_empty())
            .then(|| format!("Did you mean: `{}`?", self.similar.join("`, `")))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS65GameStringUnknown {
    #[must_use]
    pub fn new(
        key: String,
        positions: Vec<Position>,
        similar: Vec<String>,
        severity: Severity,
    ) -> Self {
        Self {
            key,
            positions,
            similar,
            severity,
            diagnostic: None,
        }
        .generate_processed()
    }

    fn generate_processed(mut self) -> Self {
        let mut diagnostic = Diagnostic::from_code(&self);
        if let Some(position) = self.positions.first() {
            let source = position.path().read_to_string().unwrap_or_default();
            diagnostic.labels.push(
                Label::primary(
                    position.path().clone(),
                    key_span(&source, &self.key, position.span()),
                )
                .with_message(self.label_message()),
            );
        }
        self.diagnostic = Some(diagnostic);
        self
    }
}

/// The span of the whole key, when it is written out where `token`, which can
/// be only its opening quote, starts.
fn key_span(source: &str, key: &str, token: Range<usize>) -> Range<usize> {
    let Some(rest) = source.get(token.start..) else {
        return token;
    };
    let start = token.start + (rest.len() - rest.trim_start_matches(['"', '\'', '$']).len());
    let end = start + key.len();
    if source
        .get(start..end)
        .is_some_and(|written| written.eq_ignore_ascii_case(key))
    {
        start..end
    } else {
        token
    }
}

#[cfg(test)]
mod tests {
    use super::{is_game_string, key_span};

    #[test]
    fn only_complete_game_strings() {
        assert!(is_game_string("str_a3_radio_b"));
        assert!(is_game_string("str_3den_open"));
        assert!(!is_game_string("str_a3_"));
        assert!(!is_game_string("str_a3_%1"));
        assert!(!is_game_string("str_ace_medical_bandage"));
    }

    #[test]
    fn labels_the_key() {
        let source = "a = \"$STR_A3_x\"; b = NAME;";
        assert_eq!(key_span(source, "str_a3_x", 4..5), 6..14);
        assert_eq!(key_span(source, "str_a3_x", 21..25), 21..25);
    }
}
