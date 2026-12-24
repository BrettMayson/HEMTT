use std::{ops::Range, sync::Arc};

use arma3_wiki::model::{Locality, Value};
use hemtt_common::config::LintConfig;
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{
    analyze::LintData, parser::database::Database, BinaryCommand, Expression, Statement, Statements,
};

crate::analyze::lint!(LintS35CountSkippable);

impl Lint<LintData> for LintS35CountSkippable {
    fn ident(&self) -> &'static str {
        "count_skipable"
    }
    fn sort(&self) -> u32 {
        350
    }
    fn description(&self) -> &'static str {
        "Checks for use of `count` when `findIf` could possibly be used instead"
    }
    fn documentation(&self) -> &'static str {
        r"
        ### Example

**Incorrect**
```sqf
{alive _x} count allUnits > 0 // has to check every single unit even if the first is alive
```
**Correct**
```sqf
allUnits findIf {alive _x} != -1
```
### Explanation

When checking if any elements in an array match a condition, using `findIf` can be more efficient than `count`, as `findIf` can stop searching once a match is found.

It is not reported when the code does something to the elements, as then it has to run for all of them:

```sqf
{_x setDamage 1; alive _x} count allUnits == 0; // not reported
```

Check [the wiki](https://community.bistudio.com/wiki/findIf) to learn more about `findIf` optimization.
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
    type Target = Expression;

    fn run(
        &self,
        _project: Option<&hemtt_common::config::ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Self::Target,
        data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Expression::BinaryCommand(comparison, lhs, rhs, span) = target else {
            return Vec::new();
        };
        let (code, count, reversed) = if let Some((code, count)) = count_of_code(lhs)
            && is_zero(rhs)
        {
            (code, count, false)
        } else if let Some((code, count)) = count_of_code(rhs)
            && is_zero(lhs)
        {
            (code, count, true)
        } else {
            return Vec::new();
        };
        let Some(any_found) = any_found(comparison.as_str(), reversed) else {
            return Vec::new();
        };
        if has_effects(code, &data.database) {
            return Vec::new();
        }
        let (span, suggestion) = (!reversed)
            .then(|| suggestion(processed, count, span, &rhs.span(), any_found))
            .flatten()
            .map_or_else(|| (span.clone(), None), |(span, text)| (span, Some(text)));
        vec![Arc::new(CodeS35CountSkippable::new(
            span,
            suggestion,
            processed,
            config.severity(),
        ))]
    }
}

/// The code of a `{ } count array`, and where `count` is
fn count_of_code(expression: &Expression) -> Option<(&Statements, &Range<usize>)> {
    let Expression::BinaryCommand(BinaryCommand::Named(name), code, _, span) = expression else {
        return None;
    };
    let Expression::Code(code) = &**code else {
        return None;
    };
    name.eq_ignore_ascii_case("count").then_some((code, span))
}

fn is_zero(expression: &Expression) -> bool {
    matches!(expression, Expression::Number(number, _) if number.0 == 0.0)
}

/// If comparing a count to 0 is true when there is a match, or when there is none.
/// `None` if it is the same for every count.
fn any_found(comparison: &str, reversed: bool) -> Option<bool> {
    match (comparison.to_ascii_lowercase().as_str(), reversed) {
        ("==" | "isequalto", _) | ("<=", false) | (">=", true) => Some(false),
        ("!=" | "isnotequalto", _) | (">", false) | ("<", true) => Some(true),
        _ => None,
    }
}

/// Commands that change something, but aren't marked with an effect on the wiki and return something
const CHANGES: &[&str] = &[
    "add", "append", "call", "compile", "create", "delete", "exec", "insert", "merge", "push",
    "remoteexec", "remove", "set", "spawn",
];

/// If the code does more than find something out, so it can't stop at the first match
fn has_effects(code: &Statements, database: &Database) -> bool {
    code.walk_statements()
        .into_iter()
        .any(|statement| !matches!(statement, Statement::Expression(..) | Statement::AssignLocal(..)))
        || code
            .walk_expressions()
            .into_iter()
            .filter_map(Expression::command_name)
            .any(|name| command_has_effects(&name.to_ascii_lowercase(), database))
}

fn command_has_effects(name: &str, database: &Database) -> bool {
    if CHANGES.iter().any(|prefix| name.starts_with(prefix)) {
        return true;
    }
    // operators aren't needed here, they never change anything
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return false;
    }
    let Some(command) = database.wiki().commands().get(name) else {
        return true;
    };
    *command.effect_loc() != Locality::Unspecified
        || (!CONTROL.contains(&name)
            && command
                .syntax()
                .iter()
                .all(|syntax| *syntax.ret().typ() == Value::Nothing))
}

/// Control flow, what is in it is checked on its own
const CONTROL: &[&str] = &["if", "then", "else", "exitwith", "switch", "do", "case", "default"];

/// `array findIf { } != -1`, and the code it replaces.
///
/// Only when all of it is written in one place, code with macros in it would be expanded.
fn suggestion(
    processed: &Processed,
    count: &Range<usize>,
    comparison: &Range<usize>,
    zero: &Range<usize>,
    any_found: bool,
) -> Option<(Range<usize>, String)> {
    let source = processed.as_str();
    // spans are in characters, they are only the same as bytes in ASCII
    if !source.is_ascii() {
        return None;
    }
    let start = open_brace(source.get(..count.start)?)?;
    let code = source.get(start..count.start)?.trim_end();
    let array = source.get(count.end..comparison.start)?.trim();
    if !balanced(array) {
        return None;
    }
    let from = processed.mapping(start)?;
    let to = processed.mapping(zero.end.checked_sub(1)?)?;
    let (_, file) = processed.source(from.source())?;
    if from.source() != to.source()
        || file.get(from.original_start()..to.original_end())? != source.get(start..zero.end)?
    {
        return None;
    }
    let comparison = if any_found { "!=" } else { "==" };
    Some((
        start..zero.end,
        format!("{array} findIf {code} {comparison} -1"),
    ))
}

/// Where the block that ends the text starts, `None` if a string in it has braces
fn open_brace(before: &str) -> Option<usize> {
    let before = before.trim_end();
    if !before.ends_with('}') {
        return None;
    }
    let mut depth = 0usize;
    let mut quote = None;
    for (index, c) in before.char_indices().rev() {
        match c {
            '"' | '\'' if quote.is_none() => quote = Some(c),
            '"' | '\'' if quote == Some(c) => quote = None,
            '{' | '}' if quote.is_some() => return None,
            '}' => depth += 1,
            '{' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn balanced(source: &str) -> bool {
    let mut depth = 0i32;
    for c in source.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS35CountSkippable {
    span: Range<usize>,
    suggestion: Option<String>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS35CountSkippable {
    fn ident(&self) -> &'static str {
        "L-S35"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#count_skipable")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        "count could be replaced with findIf".to_string()
    }
    fn label_message(&self) -> String {
        "count compared to 0".to_string()
    }
    fn note(&self) -> Option<String> {
        Some("using `findIf` can skip unnecessary checks once a match is found".to_string())
    }
    fn suggestion(&self) -> Option<String> {
        self.suggestion.clone()
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS35CountSkippable {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        suggestion: Option<String>,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            suggestion,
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
