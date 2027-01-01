use std::{ops::Range, sync::Arc};

use arma3_wiki::model::{EventHandlerNamespace, ParsedEventHandler, Version};
use hemtt_common::{
    config::{LintConfig, ProjectConfig},
    similar_values,
};
use hemtt_workspace::{
    WorkspacePath,
    addons::Addon,
    lint::{AnyLintRunner, Lint, LintGroupRunner},
    reporting::{Code, Codes, Diagnostic, Label, Processed, Severity},
};

use crate::{
    BinaryCommand, Expression, Statement, Statements, UnaryCommand,
    analyze::{
        LintData, extract_constant,
        inspector::event_handlers::{find_events, has_known_parameters},
    },
    parser::database::Database,
};

pub struct LintS02EventInsufficientVersion;

impl Lint<LintData> for LintS02EventInsufficientVersion {
    fn ident(&self) -> &'static str {
        "event_insufficient_version"
    }

    fn sort(&self) -> u32 {
        20
    }

    fn doc_ident(&self) -> String {
        "02IV".to_string()
    }

    fn description(&self) -> &'static str {
        "Checks for event handlers that require a newer version than specified in CfgPatches"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```hpp
class CfgPatches {
    class MyAddon {
        units[] = {};
        weapons[] = {};
        requiredVersion = 2.00;
    };
};
```
```sqf
_this addEventHandler ["OpticsModeChanged", { // Requires 2.10
    hint 'Optics mode changed';
}];
```

Check [the wiki](https://community.bistudio.com/wiki/Arma_3:_Event_Handlers) to see what in version events were introduced.
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::fatal()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![]
    }
}

pub struct LintS02EventUnknown;

impl Lint<LintData> for LintS02EventUnknown {
    fn ident(&self) -> &'static str {
        "event_unknown"
    }

    fn sort(&self) -> u32 {
        21
    }

    fn doc_ident(&self) -> String {
        "02UE".to_string()
    }

    fn description(&self) -> &'static str {
        "Checks for unknown event used in event handlers"
    }

    fn documentation(&self) -> &'static str {
        r#"### Configuration

- **ignore**: List of unknown event names to ignore

```toml
[lints.sqf.event_unknown]
options.ignore = [
    "HealingReceived",
]
```

### Example

**Incorrect**
```sqf
_this addEventHandler ["HealingReceived", { // HealingReceived is not a valid event
    hint 'Healing received';
}];
```

Check [the wiki](https://community.bistudio.com/wiki/Arma_3:_Event_Handlers) to see what events are available.
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![]
    }
}

pub struct LintS02EventIncorrectCommand;

impl Lint<LintData> for LintS02EventIncorrectCommand {
    fn ident(&self) -> &'static str {
        "event_incorrect_command"
    }

    fn sort(&self) -> u32 {
        22
    }

    fn doc_ident(&self) -> String {
        "02IC".to_string()
    }

    fn description(&self) -> &'static str {
        "Checks for event handlers used with incorrect commands"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
_this addEventHandler ["MPHit", {
    hint 'Hit';
}];
```
**Correct**
```sqf
_this addMPEventHandler ["MPHit", {
    hint 'Hit';
}];
```
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![]
    }
}

pub struct LintS02EventParams;

impl Lint<LintData> for LintS02EventParams {
    fn ident(&self) -> &'static str {
        "event_params"
    }

    fn sort(&self) -> u32 {
        23
    }

    fn doc_ident(&self) -> String {
        "02EP".to_string()
    }

    fn description(&self) -> &'static str {
        "Checks for `params` in event handlers that the event does not pass"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```sqf
_unit addEventHandler ["Engine", {
    params ["_vehicle", "_engineState", "_driver"]; // Engine only passes 2 parameters
}];
```
**Correct**
```sqf
_unit addEventHandler ["Engine", {
    params ["_vehicle", "_engineState"];
    private _driver = driver _vehicle;
}];
```

### Explanation

A variable for a parameter that the event does not pass is always undefined.

Parameters that were added to the event in a newer version than the `requiredVersion` in `CfgPatches` are reported too. Variables with a default value are never reported.

Check [the wiki](https://community.bistudio.com/wiki/Arma_3:_Event_Handlers) to see what is passed to each event.
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![]
    }
}

#[must_use]
/// The lints that [`EventHandlerRunner`] reports, they are not in [`SQF_LINTS`](crate::analyze::SQF_LINTS)
pub fn event_handler_lints() -> hemtt_workspace::lint::Lints<LintData> {
    vec![
        Arc::new(Box::new(LintS02EventUnknown)),
        Arc::new(Box::new(LintS02EventIncorrectCommand)),
        Arc::new(Box::new(LintS02EventInsufficientVersion)),
        Arc::new(Box::new(LintS02EventParams)),
    ]
}

pub struct EventHandlerRunner;
impl LintGroupRunner<LintData> for EventHandlerRunner {
    type Target = Statements;
    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &std::collections::HashMap<String, LintConfig>,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Statements,
        data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let mut codes: Codes = Vec::new();
        for expression in target.walk_expressions() {
            let Some((ns, name, id, target)) = get_namespaces(expression) else {
                continue;
            };
            if ns.is_empty() {
                continue;
            }
            if name.contains("UserAction") {
                // Requires arma3-wiki to parse and provide https://community.bistudio.com/wiki/inputAction/actions
                continue;
            }
            if let Some(config) = config.get("event_params") {
                codes.extend(check_params(
                    expression, &ns, &id.0, processed, data, config,
                ));
            }
            let eh = data.database.wiki().event_handler(&id.0);
            codes.extend(check_unknown(
                &ns,
                &name,
                &id,
                target.map(|t| &**t),
                &eh,
                processed,
                &data.database,
                config,
            ));
            if config.contains_key("event_insufficient_version") {
                codes.extend(check_version(
                    data.addon.as_ref().expect("addon will exist"),
                    &ns,
                    &name,
                    &id,
                    &eh,
                    processed,
                    &data.database,
                ));
            }
        }
        codes
    }
}

#[allow(clippy::too_many_arguments)]
fn check_unknown(
    ns: &[EventHandlerNamespace],
    name: &str,
    id: &(Arc<str>, &Range<usize>),
    target: Option<&Expression>,
    eh: &[(EventHandlerNamespace, &ParsedEventHandler)],
    processed: &Processed,
    database: &Database,
    configs: &std::collections::HashMap<String, LintConfig>,
) -> Codes {
    if eh.is_empty() {
        // not in the configs if it is disabled
        let Some(config) = configs.get("event_unknown") else {
            return Vec::new();
        };
        if let Some(toml::Value::Array(ignore)) = config.option("ignore")
            && ignore
                .iter()
                .any(|i| i.as_str().is_some_and(|i| i.eq_ignore_ascii_case(&id.0)))
        {
            return Vec::new();
        }
        return vec![Arc::new(CodeS02UnknownEvent::new(
            ns,
            id.1.clone(),
            name.to_owned(),
            id.0.clone(),
            processed,
            database,
            config.severity(),
        ))];
    }

    let Some(config) = configs.get("event_incorrect_command") else {
        return Vec::new();
    };
    if ns.iter().any(|n| eh.iter().any(|(ns, _)| ns == n)) {
        return Vec::new();
    }
    vec![Arc::new(CodeS02IncorrectCommand::new(
        id.1.clone(),
        name.to_owned(),
        id.0.clone(),
        target.and_then(extract_constant),
        eh.iter().map(|(ns, _)| ns).copied().collect(),
        processed,
        database,
        config.severity(),
    ))]
}

fn check_version(
    addon: &Addon,
    ns: &[EventHandlerNamespace],
    name: &str,
    id: &(Arc<str>, &Range<usize>),
    eh: &[(EventHandlerNamespace, &ParsedEventHandler)],
    processed: &Processed,
    database: &Database,
) -> Codes {
    let Some(required) = addon.build_data().required_version() else {
        // TODO what to do here?
        return Vec::new();
    };
    let Some((_, eh)) = eh.iter().find(|(ins, _)| ns.contains(ins)) else {
        return Vec::new();
    };
    let Some(since) = eh.since() else {
        return Vec::new();
    };
    let Some(version) = since.arma_3() else {
        return Vec::new();
    };
    let mut errors: Codes = Vec::new();
    let wiki_version = arma3_wiki::model::Version::new(
        u8::try_from(required.0.major()).unwrap_or_default(),
        u8::try_from(required.0.minor()).unwrap_or_default(),
    );
    let required = (wiki_version, required.1, required.2);
    if wiki_version < *version {
        errors.push(Arc::new(CodeS02InsufficientVersion::new(
            name.to_owned(),
            id.1.clone(),
            *version,
            required,
            *database.wiki().version(),
            processed,
        )));
    }
    errors
}

/// Check the variables that `params` creates from `_this` against what the event passes
fn check_params(
    expression: &Expression,
    ns: &[EventHandlerNamespace],
    event: &str,
    processed: &Processed,
    data: &LintData,
    config: &LintConfig,
) -> Codes {
    let (Expression::UnaryCommand(_, arguments, _) | Expression::BinaryCommand(_, _, arguments, _)) =
        expression
    else {
        return Vec::new();
    };
    let Expression::Array(arguments, _) = &**arguments else {
        return Vec::new();
    };
    let Some(Expression::Code(code)) = arguments.get(1) else {
        return Vec::new();
    };
    let events = find_events(&data.database, ns, event);
    if events.is_empty() || !events.iter().all(|(_, event)| has_known_parameters(event)) {
        return Vec::new();
    }
    let required = data
        .addon
        .as_ref()
        .and_then(|addon| addon.build_data().required_version());
    let mut codes: Codes = Vec::new();
    for (index, (name, span)) in code
        .content()
        .iter()
        .find_map(this_params)
        .unwrap_or_default()
    {
        // with the same name in several namespaces, the one that passes the most is used
        let passed: Vec<_> = events
            .iter()
            .filter_map(|(_, event)| event.params().get(index).map(|param| (event, param)))
            .collect();
        let problem = if passed.is_empty() {
            let count = events.iter().map(|(_, event)| event.params().len()).max();
            ParamProblem::NotPassed(count.unwrap_or_default())
        } else {
            let since = passed
                .iter()
                .map(|(event, param)| {
                    let since = param.since()?.arma_3()?;
                    // the event itself has its own lint
                    let event = event.since().and_then(|since| since.arma_3());
                    event.is_none_or(|event| event < since).then_some(*since)
                })
                .min_by_key(|since| since.map(|since| (since.major(), since.minor())))
                .flatten();
            let (Some(since), Some(required)) = (since, &required) else {
                continue;
            };
            let version = Version::new(
                u8::try_from(required.0.major()).unwrap_or_default(),
                u8::try_from(required.0.minor()).unwrap_or_default(),
            );
            if version >= since {
                continue;
            }
            ParamProblem::Newer {
                since,
                required: (version, required.1.clone(), required.2.clone()),
            }
        };
        codes.push(Arc::new(CodeS02EventParams::new(
            span,
            event.to_string(),
            name.to_string(),
            problem,
            config.severity(),
            processed,
        )));
    }
    codes
}

/// The variables without a default value in `params [...]` or `_this params [...]`, and their index
#[allow(clippy::type_complexity)]
fn this_params(statement: &Statement) -> Option<Vec<(usize, (Arc<str>, Range<usize>))>> {
    let Statement::Expression(expression, _) = statement else {
        return None;
    };
    let variables = match expression {
        Expression::UnaryCommand(UnaryCommand::Named(name), variables, _)
            if name.eq_ignore_ascii_case("params") =>
        {
            variables
        }
        Expression::BinaryCommand(BinaryCommand::Named(name), this, variables, _)
            if name.eq_ignore_ascii_case("params")
                && matches!(&**this, Expression::Variable(this, _) if this.eq_ignore_ascii_case("_this")) =>
        {
            variables
        }
        _ => return None,
    };
    let Expression::Array(variables, _) = &**variables else {
        return None;
    };
    Some(
        variables
            .iter()
            .enumerate()
            .filter_map(|(index, variable)| match variable {
                Expression::String(name, span, _) if !name.is_empty() => {
                    Some((index, (name.clone(), span.clone())))
                }
                _ => None,
            })
            .collect(),
    )
}

#[allow(clippy::type_complexity)]
fn get_namespaces(
    expression: &Expression,
) -> Option<(
    Vec<EventHandlerNamespace>,
    String,
    (Arc<str>, &Range<usize>),
    Option<&Box<Expression>>,
)> {
    match expression {
        Expression::BinaryCommand(BinaryCommand::Named(name), target, id, _) => Some((
            EventHandlerNamespace::by_command(name),
            name.to_owned(),
            get_id(id)?,
            Some(target),
        )),
        Expression::UnaryCommand(UnaryCommand::Named(name), id, _) => Some((
            EventHandlerNamespace::by_command(name),
            name.to_owned(),
            get_id(id)?,
            None,
        )),
        _ => None,
    }
}

fn get_id(expression: &Expression) -> Option<(Arc<str>, &Range<usize>)> {
    match expression {
        Expression::String(id, span, _) => Some((id.clone(), span)),
        Expression::Array(items, _) => {
            if items.is_empty() {
                None
            } else {
                get_id(&items[0])
            }
        }
        _ => None,
    }
}

pub struct CodeS02UnknownEvent {
    span: Range<usize>,
    command: String,
    id: Arc<str>,

    similar: Vec<String>,

    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS02UnknownEvent {
    fn ident(&self) -> &'static str {
        "L-S02UE"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#event_unknown")
    }

    fn severity(&self) -> Severity {
        if self.id.eq_ignore_ascii_case("damaged") {
            Severity::Error
        } else {
            self.severity
        }
    }

    fn message(&self) -> String {
        format!("using `{}` with unknown event `{}`", self.command, self.id)
    }

    fn label_message(&self) -> String {
        format!("unknown event `{}`", self.id)
    }

    fn help(&self) -> Option<String> {
        if self.similar.is_empty() {
            None
        } else {
            Some(format!("did you mean `{}`?", self.similar.join("`, `")))
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone().map(|d| {
            if self.id.eq_ignore_ascii_case("damaged") {
                d.with_help("Damaged is a common typo for `Dammaged`. An error has been raised to prevent accidental usage.")
            } else {
                d
            }
        })
    }
}

impl CodeS02UnknownEvent {
    #[must_use]
    pub fn new(
        nss: &[EventHandlerNamespace],
        span: Range<usize>,
        command: String,
        id: Arc<str>,
        processed: &Processed,
        database: &Database,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            command,

            similar: {
                let mut haystack = Vec::new();
                for (dns, ehs) in database.wiki().event_handlers() {
                    if !nss.contains(dns) {
                        continue;
                    }
                    for eh in ehs {
                        haystack.push(eh.id());
                    }
                }
                let mut similar: Vec<String> = similar_values(&id, &haystack)
                    .into_iter()
                    .map(std::string::ToString::to_string)
                    .collect();
                similar.sort();
                similar.dedup();
                similar
            },

            id,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeS02UnknownEvent);

pub struct CodeS02IncorrectCommand {
    span: Range<usize>,
    command: String,
    id: Arc<str>,
    target: Option<(String, bool)>,

    alternatives: Vec<(String, bool)>,

    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS02IncorrectCommand {
    fn ident(&self) -> &'static str {
        "L-S02IC"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#event_incorrect_command")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        format!(
            "event `{}` was not expected for command `{}`",
            self.id, self.command
        )
    }

    fn label_message(&self) -> String {
        format!("not supported by command `{}`", self.command)
    }

    fn can_replace(&self) -> bool {
        false
    }

    fn suggestion(&self) -> Option<String> {
        if self.alternatives.len() == 1 {
            if self.alternatives[0].1 {
                if let Some((target, _)) = &self.target {
                    Some(format!(
                        "{} {} [\"{}\", {{ …",
                        target, self.alternatives[0].0, self.id
                    ))
                } else {
                    #[allow(clippy::literal_string_with_formatting_args)]
                    Some(format!(
                        "{{target}} {} [\"{}\", {{ …",
                        self.alternatives[0].0, self.id
                    ))
                }
            } else {
                Some(self.alternatives[0].0.clone())
            }
        } else {
            None
        }
    }

    fn help(&self) -> Option<String> {
        if self.alternatives.is_empty() {
            None
        } else {
            Some(format!(
                "did you mean `{}`?",
                self.alternatives
                    .iter()
                    .map(|(a, _)| a.as_str())
                    .collect::<Vec<_>>()
                    .join("`, `")
            ))
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS02IncorrectCommand {
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        span: Range<usize>,
        command: String,
        id: Arc<str>,
        target: Option<(String, bool)>,
        namespaces: Vec<EventHandlerNamespace>,
        processed: &Processed,
        database: &Database,
        severity: Severity,
    ) -> Self {
        let prefix = command.chars().take(3).collect::<String>();
        Self {
            span,
            command,
            id,
            target,
            alternatives: {
                let mut alternatives = Vec::new();
                for ns in namespaces {
                    ns.commands()
                        .iter()
                        .filter(|c| c.contains(&prefix))
                        .for_each(|c| {
                            alternatives.push(((*c).to_string(), {
                                database.wiki().commands().get(c).is_some_and(|c| {
                                    c.syntax().first().is_some_and(|s| s.call().is_binary())
                                })
                            }));
                        });
                }
                alternatives.sort();
                alternatives.dedup();
                alternatives
            },
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeS02IncorrectCommand);

enum ParamProblem {
    /// The event passes fewer parameters, with how many it does
    NotPassed(usize),
    Newer {
        since: Version,
        required: (Version, WorkspacePath, Range<usize>),
    },
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS02EventParams {
    span: Range<usize>,
    event: String,
    variable: String,
    problem: ParamProblem,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS02EventParams {
    fn ident(&self) -> &'static str {
        "L-S02EP"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#event_params")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        match &self.problem {
            ParamProblem::NotPassed(_) => {
                format!(
                    "event `{}` does not pass a value for `{}`",
                    self.event, self.variable
                )
            }
            ParamProblem::Newer { since, .. } => {
                format!(
                    "`{}` of event `{}` requires version {since}",
                    self.variable, self.event
                )
            }
        }
    }

    fn label_message(&self) -> String {
        match &self.problem {
            ParamProblem::NotPassed(_) => "always undefined".to_string(),
            ParamProblem::Newer { since, .. } => format!("requires version {since}"),
        }
    }

    fn note(&self) -> Option<String> {
        match &self.problem {
            ParamProblem::NotPassed(count) => Some(format!(
                "`{}` only passes {count} parameter{}",
                self.event,
                if *count == 1 { "" } else { "s" }
            )),
            ParamProblem::Newer { .. } => None,
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS02EventParams {
    #[must_use]
    fn new(
        span: Range<usize>,
        event: String,
        variable: String,
        problem: ParamProblem,
        severity: Severity,
        processed: &Processed,
    ) -> Self {
        Self {
            span,
            event,
            variable,
            problem,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }

    fn generate_processed(mut self, processed: &Processed) -> Self {
        let diagnostic = Diagnostic::from_code_processed(&self, self.span.clone(), processed);
        self.diagnostic = match &self.problem {
            ParamProblem::NotPassed(_) => diagnostic,
            ParamProblem::Newer {
                required: (version, path, span),
                ..
            } => diagnostic.map(|diagnostic| {
                diagnostic.with_label(Label::secondary(path.clone(), span.clone()).with_message(
                    if version.major() == 0 && version.minor() == 0 {
                        "`CfgPatches` entry doesn't specify `requiredVersion`".to_string()
                    } else {
                        format!("`CfgPatches` entry requires version {version}")
                    },
                ))
            }),
        };
        self
    }
}

pub struct CodeS02InsufficientVersion {
    event: String,
    span: Range<usize>,
    version: Version,
    required: (Option<Version>, WorkspacePath, Range<usize>),
    stable: Version,

    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS02InsufficientVersion {
    fn ident(&self) -> &'static str {
        "L-S02IV"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#event_insufficient_version")
    }

    fn message(&self) -> String {
        format!("event `{}` requires version {}", self.event, self.version)
    }

    fn label_message(&self) -> String {
        format!("requires version {}", self.version)
    }

    fn note(&self) -> Option<String> {
        if self.version > self.stable {
            Some(format!(
                "current stable version is {}. Using {} will require the development branch.",
                self.stable, self.version
            ))
        } else {
            None
        }
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS02InsufficientVersion {
    #[must_use]
    pub fn new(
        event: String,
        span: Range<usize>,
        version: Version,
        required: (Version, WorkspacePath, Range<usize>),
        stable: Version,
        processed: &Processed,
    ) -> Self {
        Self {
            event,
            span,
            version,
            required: {
                if required.0.major() == 0 && required.0.minor() == 0 {
                    (None, required.1, required.2)
                } else {
                    (Some(required.0), required.1, required.2)
                }
            },
            stable,

            diagnostic: None,
        }
        .generate_processed(processed)
    }

    fn generate_processed(mut self, processed: &Processed) -> Self {
        let Some(diag) = Diagnostic::from_code_processed(&self, self.span.clone(), processed)
        else {
            return self;
        };
        self.diagnostic = Some(diag.with_label(
            Label::secondary(self.required.1.clone(), self.required.2.clone()).with_message(
                self.required.0.map_or_else(
                    || "`CfgPatches` entry doesn't specify `requiredVersion`".to_string(),
                    |required| format!("`CfgPatches` entry requires version {required}"),
                ),
            ),
        ));
        self
    }
}
