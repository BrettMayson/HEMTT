use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

use arma3_wiki::model::Locality;
use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, BinaryCommand, Expression, NularCommand, Statement, Statements, UnaryCommand, parser::database::Database};

crate::analyze::lint!(LintS74LocalArgument);

impl Lint<LintData> for LintS74LocalArgument {
    fn ident(&self) -> &'static str {
        "local_argument"
    }
    fn sort(&self) -> u32 {
        740
    }
    fn description(&self) -> &'static str {
        "Checks for commands that need a local argument, used on an object that can be remote"
    }
    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **check_all**: Also check objects that are often local, depending on where the code runs. Default: false

```toml
[lints.sqf.local_argument]
options.check_all = true
```

### Example

**Incorrect**
```sqf
cursorObject setFuel 1;
{ _x allowDamage false } forEach allPlayers;
```

**Correct**
```sqf
[cursorObject, 1] remoteExec ["setFuel", cursorObject];
{ [_x, false] remoteExec ["allowDamage", _x] } forEach allPlayers;
// or only the ones that are local
{ _x allowDamage false } forEach (allPlayers select { local _x });
```

### Explanation

In multiplayer, every object is local to one machine, such as the player for their own unit, or the driver for a vehicle. Some commands only work for objects that are local to the machine that runs the command, the wiki has these as "Local Argument". Anywhere else they do nothing, without an error.

These are seen as objects that can be remote:
- `cursorObject` and `cursorTarget`
- `_x` when going through `allPlayers`
- Variables that are only ever set to one of these

With `check_all`, these are too:
- `vehicle player`, as it is local to the driver
- `_x` when going through `playableUnits`, `allUnits`, `allUnitsUAV`, `allDead`, `allDeadMen` or `vehicles`, as AI and empty vehicles are often local to the server

Nothing is reported in a file that uses `local`. `vehicle player` is also not reported in a file that uses `driver`.
"#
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
    type Target = Statements;
    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Statements,
        data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        // Code blocks are also `Statements`, only the one of the whole file has all of the source
        if target.source().len() != processed.as_str().len() {
            return Vec::new();
        }
        let commands: HashSet<String> = target
            .walk_expressions()
            .iter()
            .filter_map(|expression| expression.command_name().map(str::to_lowercase))
            .collect();
        if commands.contains("local") {
            return Vec::new();
        }
        let mut search = Search {
            database: &data.database,
            check_all: config
                .option("check_all")
                .and_then(toml::Value::as_bool)
                .unwrap_or(false),
            driver: commands.contains("driver"),
            variables: HashMap::new(),
            found: Vec::new(),
        };
        search.variables = search.remote_variables(target);
        search.statements(target, None);
        search
            .found
            .into_iter()
            .map(|(command, source, span)| {
                Arc::new(CodeS74LocalArgument::new(
                    span,
                    command,
                    source,
                    processed,
                    config.severity(),
                )) as Arc<dyn Code>
            })
            .collect()
    }
}

/// Often local to the server, only checked with `check_all`
const OFTEN_LOCAL_LISTS: [&str; 6] = [
    "playableUnits",
    "allUnits",
    "allUnitsUAV",
    "allDead",
    "allDeadMen",
    "vehicles",
];

struct Search<'a> {
    database: &'a Database,
    /// Also check what is often local, depending on where the code runs
    check_all: bool,
    /// The file uses `driver`, so it can be checking who is driving
    driver: bool,
    /// Variables that can be remote, and what they are set to
    variables: HashMap<String, String>,
    /// The command, what can be remote and where that is
    found: Vec<(String, String, Range<usize>)>,
}

impl Search<'_> {
    /// Variables that are always set to something that can be remote
    fn remote_variables(&self, statements: &Statements) -> HashMap<String, String> {
        let mut variables: HashMap<String, Option<String>> = HashMap::new();
        for statement in statements.walk_statements() {
            let (Statement::AssignLocal(name, value, _) | Statement::AssignGlobal(name, value, _)) =
                statement
            else {
                continue;
            };
            let source = self.source(value, None);
            variables
                .entry(name.to_lowercase())
                .and_modify(|existing| {
                    if source.is_none() {
                        *existing = None;
                    }
                })
                .or_insert(source);
        }
        // These are also set in ways that are not an assignment
        for expression in statements.walk_expressions() {
            if let Expression::UnaryCommand(UnaryCommand::Named(command), names, _)
            | Expression::BinaryCommand(BinaryCommand::Named(command), _, names, _) = expression
                && (command.eq_ignore_ascii_case("params")
                    || command.eq_ignore_ascii_case("private"))
            {
                for expression in names.walk_expressions() {
                    if let Expression::String(name, _, _) = expression {
                        variables.insert(name.to_lowercase(), None);
                    }
                }
            }
        }
        variables
            .into_iter()
            .filter_map(|(name, source)| Some((name, source?)))
            .collect()
    }

    /// What can be remote, if the expression can be
    fn source(&self, expression: &Expression, list: Option<&str>) -> Option<String> {
        match expression {
            Expression::NularCommand(NularCommand { name }, _) => ["cursorObject", "cursorTarget"]
                .into_iter()
                .find(|command| command.eq_ignore_ascii_case(name))
                .map(str::to_string),
            Expression::UnaryCommand(UnaryCommand::Named(command), unit, _)
                if self.check_all
                    && command.eq_ignore_ascii_case("vehicle")
                    && !self.driver =>
            {
                matches!(&**unit, Expression::NularCommand(NularCommand { name }, _)
                    if name.eq_ignore_ascii_case("player"))
                .then(|| "vehicle player".to_string())
            }
            Expression::Variable(name, _) if name.eq_ignore_ascii_case("_x") => {
                list.map(|list| format!("_x` from `{list}"))
            }
            Expression::Variable(name, _) => self.variables.get(&name.to_lowercase()).cloned(),
            _ => None,
        }
    }

    fn statements(&mut self, statements: &Statements, list: Option<&str>) {
        for statement in statements.content() {
            let (Statement::Expression(expression, _)
            | Statement::AssignLocal(_, expression, _)
            | Statement::AssignGlobal(_, expression, _)) = statement;
            self.expression(expression, list);
        }
    }

    /// `list` is what `_x` is from
    fn expression(&mut self, expression: &Expression, list: Option<&str>) {
        match expression {
            Expression::Code(code) => self.statements(code, list),
            Expression::Array(items, _) | Expression::ConsumableArray(items, _) => {
                for item in items {
                    self.expression(item, list);
                }
            }
            Expression::UnaryCommand(command, argument, _) => {
                self.command(command.as_str(), argument, list);
                self.expression(argument, list);
            }
            Expression::BinaryCommand(command, lhs, rhs, _) => {
                self.command(command.as_str(), lhs, list);
                // The code of these has its own `_x`
                match command.as_str().to_ascii_lowercase().as_str() {
                    "foreach" | "foreachreversed" | "count" => {
                        self.expression(lhs, self.remote_list(rhs));
                        self.expression(rhs, list);
                    }
                    "apply" | "select" | "findif" => {
                        self.expression(lhs, list);
                        self.expression(rhs, self.remote_list(lhs));
                    }
                    _ => {
                        self.expression(lhs, list);
                        self.expression(rhs, list);
                    }
                }
            }
            _ => {}
        }
    }

    fn command(&mut self, command: &str, argument: &Expression, list: Option<&str>) {
        let Some(source) = self.source(argument, list) else {
            return;
        };
        let Some(wiki) = self
            .database
            .wiki()
            .commands()
            .get(&command.to_ascii_lowercase())
        else {
            return;
        };
        if *wiki.argument_loc() == Locality::Local {
            self.found
                .push((wiki.name().to_string(), source, argument.full_span()));
        }
    }

    /// The command that returned the list, also when some are left out
    fn remote_list(&self, expression: &Expression) -> Option<&'static str> {
        match expression {
            Expression::NularCommand(NularCommand { name }, _) => {
                if name.eq_ignore_ascii_case("allPlayers") {
                    return Some("allPlayers");
                }
                OFTEN_LOCAL_LISTS
                    .into_iter()
                    .find(|command| self.check_all && command.eq_ignore_ascii_case(name))
            }
            Expression::BinaryCommand(BinaryCommand::Sub, lhs, _, _) => self.remote_list(lhs),
            Expression::BinaryCommand(BinaryCommand::Named(command), lhs, rhs, _)
                if command.eq_ignore_ascii_case("select") && rhs.is_code() =>
            {
                self.remote_list(lhs)
            }
            _ => None,
        }
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS74LocalArgument {
    span: Range<usize>,
    command: String,
    source: String,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS74LocalArgument {
    fn ident(&self) -> &'static str {
        "L-S74"
    }
    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#local_argument")
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> String {
        format!(
            "`{}` only works on local objects, `{}` can be remote",
            self.command, self.source
        )
    }
    fn label_message(&self) -> String {
        "can be remote".to_string()
    }
    fn help(&self) -> Option<String> {
        Some(format!(
            "use `remoteExec [\"{}\", ...]` with the object as the target, or check `local` first",
            self.command
        ))
    }
    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS74LocalArgument {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        command: String,
        source: String,
        processed: &Processed,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            command,
            source,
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
