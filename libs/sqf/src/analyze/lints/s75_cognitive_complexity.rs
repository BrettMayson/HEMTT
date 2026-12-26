use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, LintEnabled, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{BinaryCommand, Expression, Statement, Statements, UnaryCommand, analyze::LintData};

crate::analyze::lint!(LintS75CognitiveComplexity);

impl Lint<LintData> for LintS75CognitiveComplexity {
    fn ident(&self) -> &'static str {
        "cognitive_complexity"
    }
    fn sort(&self) -> u32 {
        750
    }
    fn description(&self) -> &'static str {
        "Checks for functions that are hard to understand"
    }
    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **max**: The highest complexity a function can have. Default is 25.

```toml
[lints.sqf.cognitive_complexity]
options.max = 25
```

### Example

This function has a complexity of 7. Nothing is hard about a single `if`, but every level of nesting is one more thing to remember while reading.

```sqf
{
    if (alive _x) then {                  // +2 (nested in 1)
        if (_x call my_fnc_canHeal) then { // +3 (nested in 2)
            _x setDamage 0;
        } else {                           // +1
            _x setVariable ["my_waiting", true];
        };
    };
} forEach _units;                         // +1
```

Leaving early does the same with a complexity of 3.

```sqf
{
    if (!alive _x) then { continue };      // +2 (nested in 1)
    _x call my_fnc_tryHeal;
} forEach _units;                         // +1
```

### Explanation

This is the [cognitive complexity](https://www.sonarsource.com/resources/cognitive-complexity/) that is used for other languages:

- `if`, `switch`, `for`, `forEach`, `while`, `waitUntil` and `catch` add 1, and 1 more for every level they are nested in.
- `else` adds 1. `else { if ... }` with nothing else in it counts as one `else if`, and isn't more nested.
- A row of the same `&&` or `||` adds 1, `a && b && c` is as simple as `a && b`.
- `breakTo` and `breakOut` add 1.
- The code of `apply`, `select`, `count` and `findIf` adds nothing, but what is in it is nested.

Each file is a function, and so is code in it that is kept or given to something else, like event handlers, `spawn`, and `private _fnc_name = { ... }`. They are counted on their own.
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
    type Target = Statements;
    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Statements,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        // Code blocks are also `Statements`, only the one of the whole file has all of the source
        if target.source().len() != processed.as_str().len() {
            return Vec::new();
        }
        let max = config
            .option("max")
            .and_then(toml::Value::as_integer)
            .and_then(|max| usize::try_from(max).ok())
            .unwrap_or(25);
        functions(target)
            .into_iter()
            .filter(|function| function.complexity > max)
            .map(|function| -> Arc<dyn Code> {
                let start = opening(processed.as_str(), function.start);
                Arc::new(CodeS75CognitiveComplexity::new(
                    start..start + 1,
                    function.complexity,
                    max,
                    processed,
                    config.severity(),
                ))
            })
            .collect()
    }
}

struct Function {
    /// Where it is reported
    start: usize,
    complexity: usize,
}

/// The file, and every block of code in it that isn't run by the code around it
fn functions(file: &Statements) -> Vec<Function> {
    let mut functions = Vec::new();
    let mut pending = vec![file];
    while let Some(code) = pending.pop() {
        let Some(first) = code.content().first() else {
            continue;
        };
        let mut counter = Counter {
            complexity: 0,
            functions: Vec::new(),
        };
        counter.statements(code, 0);
        functions.push(Function {
            start: match first {
                Statement::Expression(expression, _) => expression.full_span().start,
                _ => first.span().start,
            },
            complexity: counter.complexity,
        });
        pending.extend(counter.functions);
    }
    functions.sort_by_key(|function| function.start);
    functions
}

/// Where the brackets before a position are opened, as the span of code starts after its `{`
fn opening(source: &str, start: usize) -> usize {
    // positions are in characters, they are only the same as bytes in ASCII
    if !source.is_ascii() {
        return start;
    }
    let Some(before) = source.get(..start) else {
        return start;
    };
    let before =
        before.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '{' | '[' | '('));
    source[before.len()..start]
        .find(['{', '[', '('])
        .map_or(start, |bracket| before.len() + bracket)
}

struct Counter<'a> {
    complexity: usize,
    /// Code that is counted on its own
    functions: Vec<&'a Statements>,
}

impl<'a> Counter<'a> {
    fn statements(&mut self, statements: &'a Statements, nesting: usize) {
        for statement in statements.content() {
            match statement {
                Statement::AssignGlobal(_, expression, _)
                | Statement::AssignLocal(_, expression, _)
                | Statement::Expression(expression, _) => self.expression(expression, nesting),
            }
        }
    }

    /// An expression that runs at `nesting` if it is code
    fn run(&mut self, expression: &'a Expression, nesting: usize) {
        if let Expression::Code(code) = expression {
            self.statements(code, nesting);
        } else {
            self.expression(expression, nesting);
        }
    }

    fn expression(&mut self, expression: &'a Expression, nesting: usize) {
        match expression {
            Expression::Code(code) => self.functions.push(code),
            Expression::Array(items, _) | Expression::ConsumableArray(items, _) => {
                for item in items {
                    self.expression(item, nesting);
                }
            }
            Expression::UnaryCommand(command, rhs, _) => self.unary(command, rhs, nesting),
            Expression::BinaryCommand(command, lhs, rhs, _) => {
                self.binary(command, lhs, rhs, nesting);
            }
            Expression::String(..)
            | Expression::Number(..)
            | Expression::Boolean(..)
            | Expression::NularCommand(..)
            | Expression::Variable(..) => {}
        }
    }

    fn unary(&mut self, command: &UnaryCommand, rhs: &'a Expression, nesting: usize) {
        match command.as_str().to_ascii_lowercase().as_str() {
            "waituntil" => {
                self.complexity += 1 + nesting;
                self.run(rhs, nesting + 1);
            }
            // the condition of `while`, code that is run in place, and what the `switch` already nests
            "while" | "call" | "isnil" | "try" | "default" => self.run(rhs, nesting),
            // `for [{ }, { }, { }]`
            "for" => {
                if let Expression::Array(items, _) = rhs {
                    for item in items {
                        self.run(item, nesting);
                    }
                }
            }
            "count" => self.run(rhs, nesting + 1),
            "breakto" | "breakout" => {
                self.complexity += 1;
                self.expression(rhs, nesting);
            }
            _ => self.expression(rhs, nesting),
        }
    }

    fn binary(
        &mut self,
        command: &BinaryCommand,
        lhs: &'a Expression,
        rhs: &'a Expression,
        nesting: usize,
    ) {
        match command {
            BinaryCommand::And | BinaryCommand::Or => {
                self.complexity += 1;
                self.logic(command, lhs, nesting);
                self.logic(command, rhs, nesting);
                return;
            }
            // `case x: { }`
            BinaryCommand::Associate => {
                self.expression(lhs, nesting);
                self.run(rhs, nesting);
                return;
            }
            _ => {}
        }
        match command.as_str().to_ascii_lowercase().as_str() {
            "then" => {
                self.complexity += 1 + nesting;
                self.expression(lhs, nesting);
                self.branches(rhs, nesting);
            }
            "exitwith" | "catch" => {
                self.complexity += 1 + nesting;
                self.run(lhs, nesting);
                self.run(rhs, nesting + 1);
            }
            "do" => {
                self.expression(lhs, nesting);
                if is_unary(lhs, "with") {
                    self.run(rhs, nesting);
                } else {
                    self.complexity += 1 + nesting;
                    self.run(rhs, nesting + 1);
                }
            }
            "foreach" | "foreachreversed" => {
                self.complexity += 1 + nesting;
                self.run(lhs, nesting + 1);
                self.expression(rhs, nesting);
            }
            "call" => {
                self.expression(lhs, nesting);
                self.run(rhs, nesting);
            }
            "count" | "findif" | "select" | "apply" => {
                self.run(lhs, nesting + 1);
                self.run(rhs, nesting + 1);
            }
            "breakout" => {
                self.complexity += 1;
                self.expression(lhs, nesting);
                self.expression(rhs, nesting);
            }
            _ => {
                self.expression(lhs, nesting);
                self.expression(rhs, nesting);
            }
        }
    }

    /// What is after `then`
    fn branches(&mut self, branches: &'a Expression, nesting: usize) {
        let (then, otherwise) = match branches {
            Expression::BinaryCommand(BinaryCommand::Else, then, otherwise, _) => {
                (&**then, &**otherwise)
            }
            Expression::Array(items, _) => match items.as_slice() {
                [then, otherwise] => (then, otherwise),
                _ => return,
            },
            _ => {
                self.run(branches, nesting + 1);
                return;
            }
        };
        self.run(then, nesting + 1);
        self.complexity += 1;
        // `else { if ... }` reads as `else if`, so it is neither nested nor counted twice
        if let Some((condition, branches)) = only_if(otherwise) {
            self.expression(condition, nesting);
            self.branches(branches, nesting);
        } else {
            self.run(otherwise, nesting + 1);
        }
    }

    /// One side of `command`, which is part of the same row when it uses the same command
    fn logic(&mut self, command: &BinaryCommand, side: &'a Expression, nesting: usize) {
        let inner = match side {
            Expression::Code(code) => match code.content() {
                [Statement::Expression(expression, _)] => expression,
                _ => return self.statements(code, nesting),
            },
            _ => side,
        };
        match inner {
            Expression::BinaryCommand(same, lhs, rhs, _) if same == command => {
                self.logic(command, lhs, nesting);
                self.logic(command, rhs, nesting);
            }
            _ => self.expression(inner, nesting),
        }
    }
}

/// The condition and branches of the `if` that is all there is in a block
fn only_if(code: &Expression) -> Option<(&Expression, &Expression)> {
    let Expression::Code(code) = code else {
        return None;
    };
    let [Statement::Expression(Expression::BinaryCommand(command, lhs, rhs, _), _)] =
        code.content()
    else {
        return None;
    };
    (command.as_str().eq_ignore_ascii_case("then") && is_unary(lhs, "if"))
        .then_some((&**lhs, &**rhs))
}

fn is_unary(expression: &Expression, name: &str) -> bool {
    matches!(expression, Expression::UnaryCommand(command, _, _) if command.as_str().eq_ignore_ascii_case(name))
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS75CognitiveComplexity {
    span: Range<usize>,
    complexity: usize,
    max: usize,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS75CognitiveComplexity {
    fn ident(&self) -> &'static str {
        "L-S75"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#cognitive_complexity")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!("function has a cognitive complexity of {}", self.complexity)
    }
    fn label_message(&self) -> String {
        format!("more than {}", self.max)
    }
    fn help(&self) -> Option<String> {
        Some(
            "leave early with `exitWith` or `continue`, or move nested code into functions"
                .to_string(),
        )
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS75CognitiveComplexity {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        complexity: usize,
        max: usize,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            complexity,
            max,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeS75CognitiveComplexity);

#[cfg(test)]
mod tests {
    use hemtt_workspace::Workspace;

    use crate::parser::database::Database;

    static DATABASE: std::sync::LazyLock<Database> =
        std::sync::LazyLock::new(|| Database::a3(false));

    /// The complexity of every function in the code
    fn complexity(code: &str) -> Vec<usize> {
        use std::io::Write;
        let file = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("workspace")
            .join("test.sqf")
            .expect("join");
        file.create_file()
            .expect("create")
            .write_all(code.as_bytes())
            .expect("write");
        let processed = hemtt_preprocessor::Processor::run(
            &file,
            &hemtt_common::config::PreprocessorOptions::default(),
        )
        .expect("preprocesses");
        let statements = crate::parser::run(&DATABASE, &processed).expect("parses");
        super::functions(&statements)
            .into_iter()
            .map(|function| function.complexity)
            .collect()
    }

    #[test]
    fn documentation_examples() {
        assert_eq!(
            complexity(
                "{ if (alive _x) then { if (_x call f) then { _x setDamage 0; } else { _x setVariable ['a', true]; }; }; } forEach _units;"
            ),
            [7]
        );
        assert_eq!(
            complexity("{ if (!alive _x) then { continue }; _x call f; } forEach _units;"),
            [3]
        );
    }

    #[test]
    fn branches() {
        assert_eq!(complexity("if (a) exitWith {}; b"), [1]);
        assert_eq!(complexity("if (a) then { b } else { c }"), [2]);
        assert_eq!(complexity("if (a) then [{ b }, { c }]"), [2]);
        // `else if`
        assert_eq!(
            complexity("if (a) then { 1 } else { if (b) then { 2 } else { 3 } }"),
            [3]
        );
        assert_eq!(
            complexity("if (a) then { 1 } else { x = 1; if (b) then { 2 } }"),
            [4]
        );
        assert_eq!(
            complexity("switch (a) do { case 1: { if (b) then { c } }; default { d } }"),
            [3]
        );
        assert_eq!(complexity("try { throw 1 } catch { hint _exception }"), [1]);
    }

    #[test]
    fn loops() {
        assert_eq!(
            complexity("for '_i' from 0 to 1 do { while { a } do { b } }"),
            [3]
        );
        assert_eq!(complexity("with uiNamespace do { if (a) then { b } }"), [1]);
        assert_eq!(complexity("waitUntil { a }"), [1]);
        // nested, but not counted
        assert_eq!(complexity("a findIf { if (b) then { c } }"), [2]);
        assert_eq!(complexity("call { if (b) exitWith { c }; d }"), [1]);
    }

    #[test]
    fn logic() {
        assert_eq!(complexity("a && b && c"), [1]);
        assert_eq!(complexity("a && { b && { c } }"), [1]);
        assert_eq!(complexity("a && b || c"), [2]);
        assert_eq!(complexity("a && !(b && c)"), [2]);
    }

    #[test]
    fn opening() {
        assert_eq!(super::opening("a; { b", 5), 3);
        assert_eq!(super::opening("a; b", 3), 3);
        assert_eq!(super::opening("{ [b", 3), 0);
        assert_eq!(super::opening("b", 0), 0);
    }

    #[test]
    fn functions() {
        assert_eq!(
            complexity(
                "if (a) then { b }; private _fnc = { if (a && b) then { c } }; [] spawn { x = 1 };"
            ),
            [1, 2, 0]
        );
    }
}
