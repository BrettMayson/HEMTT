//! Inspects code, checking code args and variable usage
//!
use std::{
    collections::HashMap,
    hash::Hash,
    ops::Range,
    sync::{Arc, OnceLock},
    vec,
};

use crate::{
    BinaryCommand, Expression, Statement, Statements, UnaryCommand,
    analyze::inspector::game_value::{
        FlagType::{self},
        NilSource,
    },
    parser::{code_strings::CodeString, database::Database},
};

use arma3_wiki::model::{EventHandlerNamespace, Function};
use game_value::{CommandMatch, GameValue};
use hemtt_workspace::reporting::Processed;
use indexmap::{IndexMap, IndexSet};
use project_functions::FunctionCall;
use regex::Regex;
#[allow(unused_imports)]
use tracing::trace;
use tracing::warn;
use values::Argument;

mod commands;
pub mod event_handlers;
mod external_functions;
mod game_value;
pub mod headers;
mod issue;
pub mod project_functions;
pub mod values;
pub use issue::{InvalidArgs, Issue};

/// `_this` in code that gets its own arguments, instead of those of the code around it
const OTHER_THIS: [(&str, GameValue); 1] = [("_this", GameValue::Anything)];

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum VarSource {
    Assignment(Range<usize>, Range<usize>),
    ForLoop(Range<usize>),
    Params(Range<usize>),
    PrivateCmd(Range<usize>),
    Magic(Range<usize>),
    Ignore,
}
impl VarSource {
    #[must_use]
    pub const fn skip_errors(&self) -> bool {
        matches!(self, Self::Magic(..)) || matches!(self, Self::Ignore)
    }
    #[must_use]
    pub fn get_range(&self) -> Option<Range<usize>> {
        match self {
            Self::Assignment(range, _)
            | Self::ForLoop(range)
            | Self::Params(range)
            | Self::PrivateCmd(range)
            | Self::Magic(range) => Some(range.clone()),
            Self::Ignore => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarHolder {
    possible: IndexSet<GameValue>,
    usage: i32,
    root: bool,
    source: VarSource,
}

pub type Stack = IndexMap<String, VarHolder>;

/// Scope where variables and possible returns types are tracked
pub struct ScriptScope {
    vars_local: Vec<Stack>,
    /// Parallel to `vars_local`: when `true` at index `i`, lookups/assignments cannot cross below stack `i`
    /// (set by `privateAll`), and new local assignments do not require `private`.
    private_all: Vec<bool>,
    /// Set of possible return values from this scope
    returns_sets: Vec<Vec<IndexSet<GameValue>>>,
    expected_returns: Option<IndexSet<GameValue>>,
    /// Error suppression for scopes below this one (for trial runs of loops)
    errors_suppressed: Vec<bool>,
    /// Orphan scopes are code blocks that are created but don't appear to be called in a known way
    is_orphan_scope: bool,
}

pub struct Inspector<'a> {
    errors: IndexSet<Issue>,
    calls: IndexSet<FunctionCall>,
    vars_global: Stack,
    ignored_vars: IndexSet<String>,
    code_seen: IndexSet<Expression>,
    code_used: IndexSet<Expression>,
    code_active: IndexSet<Expression>,
    scopes: Vec<ScriptScope>,
    function_info: Option<Arc<Function>>,
    in_primary: bool,
    /// The code of strings that are run as code, by the span of the string
    code_strings: HashMap<Range<usize>, Expression>,
    in_is_nil_depth: usize,
    database: &'a Database,
}

impl<'a> Inspector<'a> {
    #[must_use]
    pub fn new(
        ignored_vars: &IndexSet<String>,
        function_info: Option<Arc<Function>>,
        code_strings: &[CodeString],
        database: &'a Database,
    ) -> Self {
        let expected_returns = function_info.as_ref().and_then(|fi| {
            let ret =
                GameValue::from_wiki_value(fi.syntax().first()?.ret().typ(), NilSource::Generic);
            if ret == IndexSet::from([GameValue::Nothing(NilSource::Generic)]) {
                // ret of just `Nothing` is just assumed to not be anything useful, so no need to check
                None
            } else {
                Some(ret)
            }
        });
        let mut inspector = Self {
            errors: IndexSet::new(),
            calls: IndexSet::new(),
            vars_global: Stack::new(),
            ignored_vars: ignored_vars.clone(),
            code_seen: IndexSet::new(),
            code_used: IndexSet::new(),
            code_active: IndexSet::new(),
            code_strings: code_strings
                .iter()
                .filter_map(|string| {
                    Some((
                        string.span().clone(),
                        Expression::Code(string.code()?.clone()),
                    ))
                })
                .collect(),
            scopes: Vec::new(),
            function_info,
            in_primary: true,
            in_is_nil_depth: 0,
            database,
        };
        inspector.scope_push(false, expected_returns);
        inspector
    }
    /// # Panics
    #[must_use]
    pub fn active_scope(&mut self) -> &mut ScriptScope {
        self.scopes.last_mut().expect("there is always a scope")
    }
    pub fn scope_push(
        &mut self,
        is_orphan_scope: bool,
        expected_returns: Option<IndexSet<GameValue>>,
    ) {
        // println!("Creating ScriptScope, orphan: {is_orphan_scope}");
        let scope = ScriptScope {
            vars_local: Vec::new(),
            private_all: Vec::new(),
            returns_sets: Vec::new(),
            expected_returns,
            is_orphan_scope,
            errors_suppressed: Vec::new(),
        };
        self.scopes.push(scope);
        let _ = self.stack_push(None, false);
        for var in &self.ignored_vars.clone() {
            self.var_assign(
                var,
                true,
                IndexSet::from([GameValue::Anything]),
                VarSource::Ignore,
            );
        }
    }
    pub fn scope_pop(&mut self) {
        let set = self.stack_pop(None);
        debug_assert!(
            !set.is_empty() && self.scopes.last().is_some_and(|s| s.vars_local.is_empty())
        );
        self.scopes.pop();
    }
    #[must_use]
    pub fn in_primary_scope(&mut self) -> bool {
        self.in_primary && self.scopes.len() == 1 && self.active_scope().vars_local.len() == 1
    }
    /// # Panics
    pub fn add_returns(&mut self, values: IndexSet<GameValue>, source: &Range<usize>) {
        let scope = self.active_scope();

        let err_opt = if scope.returns_sets.len() == 1
            && let Some(expected_returns) = &scope.expected_returns
            && !values.iter().any(|ret| match ret {
                GameValue::Anything => true,
                _ => expected_returns
                    .iter()
                    .any(|ev| GameValue::match_values(ev, ret)),
            }) {
            Some(Issue::InvalidReturnType {
                variant: InvalidArgs::InvalidReturnType {
                    expected: expected_returns.iter().cloned().collect(),
                    found: values.iter().cloned().collect(),
                    span: source.clone(),
                },
            })
        } else {
            None
        };
        scope
            .returns_sets
            .last_mut()
            .expect("stack not empty")
            .push(values);
        self.errors.extend(err_opt);
    }
    #[must_use]
    pub fn finish(mut self) -> (Vec<Issue>, Vec<FunctionCall>) {
        self.scope_pop();
        debug_assert!(self.in_primary && self.scopes.is_empty());
        self.in_primary = false;
        let unused = &self.code_seen - &self.code_used;
        for code in &unused {
            let Expression::Code(statements) = code else {
                unreachable!("only code");
            };
            self.code_used(code);
            // println!("-- Checking external scope {:?}", statements.content().len());
            self.scope_push(true, None); // create orphan scope
            self.eval_statements(statements, false);
            self.scope_pop();
        }
        (
            self.errors.into_iter().collect(),
            self.calls.into_iter().collect(),
        )
    }

    pub fn code_seen(&mut self, expression: &Expression) {
        self.code_seen.insert(expression.clone());
    }
    pub fn code_used(&mut self, expression: &Expression) {
        debug_assert!(self.code_seen.contains(expression));
        self.code_used.insert(expression.clone());
    }
    pub fn error_insert(&mut self, issue: Issue) {
        if !self.errors_suppressed() {
            self.errors.insert(issue);
        }
    }
    /// Keep a call to check once every function of the project is known
    fn call_insert(&mut self, call: FunctionCall) {
        if !self.errors_suppressed() {
            self.calls.insert(call);
        }
    }
    /// If errors are suppressed in any parent scope
    fn errors_suppressed(&mut self) -> bool {
        !self.scopes.is_empty()
            && self
                .active_scope()
                .errors_suppressed
                .iter()
                .rev()
                .skip(1)
                .any(|s| *s)
    }

    #[must_use]
    pub fn stack_push(
        &mut self,
        expression_opt: Option<&Expression>,
        suppress_errors: bool,
    ) -> Option<usize> {
        // println!("-- Stack Push {}", self.active_scope().vars_local.len());
        let return_index = match expression_opt {
            Some(expression) => {
                self.code_used(expression);
                let (index, inserted) = self.code_active.insert_full(expression.clone());
                if !inserted {
                    return None; // already active, prevent infinite recursion
                }
                Some(index)
            }
            None => None,
        };
        self.active_scope().vars_local.push(Stack::new());
        self.active_scope().private_all.push(false);
        self.active_scope().returns_sets.push(Vec::new());
        self.active_scope().errors_suppressed.push(suppress_errors);
        return_index
    }
    /// # Panics
    #[must_use]
    pub fn stack_pop(&mut self, stack_index: Option<usize>) -> IndexSet<GameValue> {
        if let Some(stack_index) = stack_index {
            let _ = self.code_active.swap_remove_index(stack_index);
        }
        // Check for unused vars in this stack level
        for (var, holder) in self
            .active_scope()
            .vars_local
            .pop()
            .expect("there is always a stack")
        {
            if holder.usage == 0
                && holder.root
                && !holder.source.skip_errors()
                && !self.ignored_vars.contains(&var)
            {
                self.error_insert(Issue::Unused(var, holder.source, false));
            }
        }
        self.active_scope().private_all.pop();
        self.active_scope().errors_suppressed.pop();
        let returns_set = self
            .active_scope()
            .returns_sets
            .pop()
            .expect("stack to exist");
        let empty = returns_set.is_empty();
        let (matched, mut merged) = GameValue::check_match_and_merge(returns_set);
        if empty {
            merged.insert(GameValue::Nothing(NilSource::EmptyStack));
        }
        if !matched {
            merged.insert(GameValue::Flag(FlagType::MismatchedTypes));
        }
        merged
    }

    pub fn var_assign(
        &mut self,
        var: &str,
        local: bool,
        possible_values: IndexSet<GameValue>,
        source: VarSource,
    ) {
        // println!(
        //     "var_assign: `{var}` local:{local} lvl: {}",
        //     self.active_scope().vars_local.len()
        // );
        let var_lower = var.to_ascii_lowercase();
        if !var_lower.starts_with('_') {
            let holder = self
                .vars_global
                .entry(var_lower)
                .or_insert_with(|| VarHolder {
                    possible: IndexSet::new(),
                    usage: 0,
                    root: true,
                    source,
                });
            holder.possible.extend(possible_values);
            return;
        }

        let mut is_root = local;
        let mut upper_root_found = is_root;
        let mut hit_private_all = false;
        let mut error_opt: Option<Issue> = None;
        let active = self.active_scope();
        for (index, (scope, &is_private_all)) in active
            .vars_local
            .iter_mut()
            .zip(active.private_all.iter())
            .rev()
            .enumerate()
        {
            if let Some(holder) = scope.get_mut(&var_lower) {
                if index == 0 {
                    // copy root status when we overwrite
                    if holder.root {
                        is_root = true;
                    }
                    if !source.skip_errors() && !holder.source.skip_errors() {
                        if holder.usage == 0 && !matches!(&holder.source, VarSource::PrivateCmd(_))
                        {
                            error_opt = Some(Issue::Unused(
                                var.to_owned(),
                                holder.source.clone(),
                                true, // overwritten before use
                            ));
                        } else if local {
                            // shadowed (only at same level and not also unused)
                            error_opt = Some(Issue::Shadowed(
                                var.to_owned(),
                                source.get_range().unwrap_or_default(),
                            ));
                        }
                    }
                } else {
                    holder.possible.extend(possible_values.clone());
                }
                if holder.root {
                    upper_root_found = true;
                }
            }
            if upper_root_found {
                break;
            }
            if is_private_all {
                hit_private_all = true;
                break;
            }
        }
        if let Some(error) = error_opt {
            self.error_insert(error);
        }

        if !upper_root_found && !local {
            is_root = true; // not private but not found in any upper scope, so treat it as root
            if !hit_private_all {
                self.error_insert(Issue::NotPrivate(
                    var.to_owned(),
                    source.get_range().unwrap_or_default(),
                ));
            }
        }

        if let Some(last) = self.active_scope().vars_local.last_mut() {
            last.insert(
                var_lower,
                VarHolder {
                    possible: possible_values,
                    usage: 0,
                    source,
                    root: is_root,
                },
            );
        }
    }

    #[must_use]
    fn is_local_defined(&self, var_lower: &str) -> bool {
        let Some(active) = self.scopes.last() else {
            return false;
        };
        for (scope, &is_private_all) in active
            .vars_local
            .iter()
            .zip(active.private_all.iter())
            .rev()
        {
            if scope.contains_key(var_lower) {
                return true;
            }
            if is_private_all {
                break;
            }
        }
        false
    }

    #[must_use]
    /// # Panics
    pub fn var_retrieve(
        &mut self,
        var: &str,
        source: &Range<usize>,
        peek: bool,
    ) -> IndexSet<(GameValue, Range<usize>)> {
        let var_lower = var.to_ascii_lowercase();
        if !var_lower.starts_with('_') {
            if !self.ignored_vars.contains(&var_lower)
                && let Some(holder) = self.vars_global.get(&var_lower)
            {
                return holder
                    .possible
                    .iter()
                    .map(|gv| (gv.clone(), source.clone()))
                    .collect();
            }
            return IndexSet::from([(GameValue::Anything, source.clone())]);
        }

        let mut found_values: Option<IndexSet<GameValue>> = None;
        let active = self.active_scope();
        for (scope, &is_private_all) in active
            .vars_local
            .iter_mut()
            .zip(active.private_all.iter())
            .rev()
        {
            if let Some(holder) = scope.get_mut(&var_lower) {
                holder.usage += 1;
                if found_values.is_none() {
                    found_values = Some(holder.possible.clone());
                }
                if holder.root {
                    break;
                }
            }
            if is_private_all {
                break;
            }
        }

        let Some(found_values) = found_values else {
            if !peek && self.in_is_nil_depth == 0 {
                let is_orphan = self.active_scope().is_orphan_scope;
                self.errors
                    .insert(Issue::Undefined(var.to_owned(), source.clone(), is_orphan));
            }
            // Just return Any so it doesn't fail everything after
            return IndexSet::from([(GameValue::Anything, source.clone())]);
        };

        found_values
            .into_iter()
            .map(|gv| (gv, source.clone()))
            .collect()
    }

    /// Checks for bad argument values if the syntax was otherwise valid (e.g. cmd that takes anything)
    /// Checked for unary and binary commands as well as assigment (=) and return values
    fn eval_check_bad_args(
        &mut self,
        debug_type: &str,
        source: &Range<usize>,
        expression: &Expression,
        mut result_set: IndexSet<GameValue>,
    ) -> IndexSet<GameValue> {
        // there should never be any valid reason to have these nil types as inputs
        if result_set.iter().any(GameValue::is_poison_nil) {
            self.error_insert(Issue::InvalidArgs {
                command: debug_type.to_string(),
                span: source.clone(),
                variant: InvalidArgs::NilResultUsed {
                    found: result_set.iter().cloned().collect(),
                    span: expression.span(),
                },
            });
        }
        // check for flag types and filter
        result_set.retain(|gv| {
            if matches!(gv, GameValue::Flag(FlagType::MismatchedTypes)) {
                self.error_insert(Issue::MismatchedTypes {
                    span: source.clone(),
                    command: debug_type.to_string(),
                });
                return false;
            }
            true
        });
        result_set
    }

    #[must_use]
    #[allow(unused_assignments)]
    /// Evaluate expression in current scope
    pub fn eval_expression(
        &mut self,
        expression: &Expression,
    ) -> IndexSet<(GameValue, Range<usize>)> {
        fn command_return(
            cmd_set: IndexSet<GameValue>,
            return_set: Option<IndexSet<GameValue>>,
            source: &Range<usize>,
        ) -> IndexSet<(GameValue, Range<usize>)> {
            // Use custom return if it exists or just use wiki set
            let mut set = return_set.unwrap_or(cmd_set);
            // If a command could return multiple values, make the nil results generic
            if set.len() > 1 {
                if set.swap_remove(&GameValue::Nothing(NilSource::CommandReturn)) {
                    set.insert(GameValue::Nothing(NilSource::Generic));
                }
                if set.swap_remove(&GameValue::Nothing(NilSource::FunctionReturn)) {
                    set.insert(GameValue::Nothing(NilSource::Generic));
                }
            }
            set.into_iter().map(|gv| (gv, source.clone())).collect()
        }
        let mut debug_type = String::new();
        let possible_values = match expression {
            Expression::Variable(var, source) => self.var_retrieve(var, source, false),
            Expression::Number(_, source) => {
                IndexSet::from([(GameValue::Number(Some(expression.clone())), source.clone())])
            }
            Expression::Boolean(_, source) => {
                IndexSet::from([(GameValue::Boolean(Some(expression.clone())), source.clone())])
            }
            Expression::String(_, source, _) => {
                IndexSet::from([(GameValue::String(Some(expression.clone())), source.clone())])
            }
            Expression::Array(array, source) => {
                let gv_array: Vec<Vec<(GameValue, Range<usize>)>> = array
                    .iter()
                    .map(|e| self.eval_expression(e).into_iter().collect())
                    .collect();
                IndexSet::from([(GameValue::Array(Some(gv_array), None), source.clone())])
            }
            Expression::NularCommand(cmd, source) => {
                debug_type = format!("[N:{}]", cmd.as_str());
                let mut cmd_set =
                    GameValue::from_cmd(expression, None, None, self.database).returns;
                if cmd_set.is_empty() {
                    warn!("cmd_set is empty on nular command `{}`", cmd.as_str()); // should not be possible
                    cmd_set.insert(GameValue::Anything); // don't cause confusing errors for code downstream
                }
                let return_set = if cmd.as_str().eq_ignore_ascii_case("nil") {
                    // nil returns a explicit Nothing
                    Some(IndexSet::from([GameValue::Nothing(NilSource::ExplicitNil)]))
                } else {
                    if cmd.as_str().eq_ignore_ascii_case("privateall") {
                        self.cmd_n_private_all();
                    }
                    None
                };
                command_return(cmd_set, return_set, source)
            }
            Expression::UnaryCommand(cmd, rhs, source) => {
                debug_type = format!("[U:{}]", cmd.as_str());
                let mut rhs_set = self
                    .eval_expression(rhs)
                    .into_iter()
                    .map(|(gv, _)| gv)
                    .collect();
                let CommandMatch {
                    returns: mut cmd_set,
                    expected_rhs,
                    syntaxes,
                    since,
                    ..
                } = GameValue::from_cmd(expression, None, Some(&rhs_set), self.database);
                if cmd_set.is_empty() {
                    self.error_insert(Issue::InvalidArgs {
                        command: debug_type.clone(),
                        span: source.clone(),
                        variant: InvalidArgs::TypeNotExpected {
                            expected: expected_rhs.into_iter().collect(),
                            found: rhs_set.iter().cloned().collect(),
                            span: source.clone(),
                        },
                    });
                    cmd_set.insert(GameValue::Anything); // don't cause confusing errors for code downstream
                } else {
                    self.check_values(
                        cmd.as_str(),
                        since,
                        &syntaxes,
                        None,
                        Some(Argument {
                            expression: rhs,
                            set: &rhs_set,
                        }),
                        source,
                    );
                    rhs_set = self.eval_check_bad_args(&debug_type, source, rhs, rhs_set);
                }
                self.eval_code_arguments(expression);
                let return_set = match cmd {
                    UnaryCommand::Named(named) => match named.to_ascii_lowercase().as_str() {
                        "params" => {
                            Some(self.cmd_generic_params(&rhs_set, &debug_type, source, None))
                        }
                        "private" => Some(self.cmd_u_private(&rhs_set)),
                        "call" => Some(
                            self.external_function_call(None, rhs)
                                .unwrap_or_else(|| self.cmd_generic_call(&rhs_set, None, false)),
                        ),
                        "default" => {
                            let returns = self.cmd_generic_call(&rhs_set, None, false);
                            self.add_returns(returns, source);
                            None
                        }
                        "isnil" => Some(self.cmd_u_is_nil(&rhs_set)),
                        "createhashmapobject" => {
                            self.cmd_u_create_hashmap_object(&rhs_set, source);
                            None
                        }
                        "while" | "waituntil" => {
                            let _ = self.cmd_generic_call(&rhs_set, None, true); // loop
                            None
                        }
                        "try" | "collect3denhistory" => {
                            // code runs immediately, in the current scope
                            let _ = self.cmd_generic_call(&rhs_set, None, false);
                            None
                        }
                        "for" => Some(self.cmd_for(&rhs_set)),
                        "compile" | "compilefinal" => self.code_of_value(&rhs_set),
                        "tostring" => Some(self.cmd_u_to_string(&rhs_set)),
                        "addmissioneventhandler"
                        | "addmusiceventhandler"
                        | "add3deneventhandler"
                        | "adduseractioneventhandler" => {
                            // `[action, event, code]` for user actions
                            let indexes = if named.eq_ignore_ascii_case("addUserActionEventHandler")
                            {
                                (1, 2)
                            } else {
                                (0, 1)
                            };
                            for possible in rhs_set {
                                let GameValue::Array(Some(gv_array), _) = possible else {
                                    continue;
                                };
                                self.event_handler(
                                    &EventHandlerNamespace::by_command(named),
                                    None,
                                    &gv_array,
                                    indexes,
                                    &[
                                        ("_thisEvent", GameValue::String(None)),
                                        ("_thisEventHandler", GameValue::Number(None)),
                                        ("_thisArgs", GameValue::Anything), // gv_array[2]?
                                    ],
                                );
                            }
                            None
                        }
                        _ => None,
                    },
                    _ => None,
                };
                command_return(cmd_set, return_set, source)
            }
            Expression::BinaryCommand(cmd, lhs, rhs, source) => {
                debug_type = format!("[B:{}]", cmd.as_str());
                let mut lhs_set = self
                    .eval_expression(lhs)
                    .into_iter()
                    .map(|(gv, _)| gv)
                    .collect();
                let mut rhs_set = self
                    .eval_expression(rhs)
                    .into_iter()
                    .map(|(gv, _)| gv)
                    .collect();
                let CommandMatch {
                    returns: mut cmd_set,
                    expected_lhs,
                    expected_rhs,
                    syntaxes,
                    since,
                } = GameValue::from_cmd(expression, Some(&lhs_set), Some(&rhs_set), self.database);
                if cmd_set.is_empty() {
                    // we must have invalid args
                    if !expected_lhs.is_empty() {
                        self.error_insert(Issue::InvalidArgs {
                            command: debug_type.clone(),
                            span: source.clone(),
                            variant: InvalidArgs::TypeNotExpected {
                                expected: expected_lhs.into_iter().collect(),
                                found: lhs_set.iter().cloned().collect(),
                                span: lhs.span(),
                            },
                        });
                    }
                    if !expected_rhs.is_empty() {
                        self.error_insert(Issue::InvalidArgs {
                            command: debug_type.clone(),
                            span: source.clone(),
                            variant: InvalidArgs::TypeNotExpected {
                                expected: expected_rhs.into_iter().collect(),
                                found: rhs_set.iter().cloned().collect(),
                                span: rhs.span(),
                            },
                        });
                    }
                    cmd_set.insert(GameValue::Anything); // don't cause confusing errors for code downstream
                } else {
                    self.check_values(
                        cmd.as_str(),
                        since,
                        &syntaxes,
                        Some(Argument {
                            expression: lhs,
                            set: &lhs_set,
                        }),
                        Some(Argument {
                            expression: rhs,
                            set: &rhs_set,
                        }),
                        source,
                    );
                    lhs_set = self.eval_check_bad_args(&debug_type, source, lhs, lhs_set);
                    rhs_set = self.eval_check_bad_args(&debug_type, source, rhs, rhs_set);
                }
                self.eval_code_arguments(expression);
                let return_set = match cmd {
                    BinaryCommand::Associate => {
                        // the : from case ToDo: these run outside of the do scope
                        let returns = self.cmd_generic_call(&rhs_set, None, false);
                        self.add_returns(returns, source);
                        None
                    }
                    BinaryCommand::And => {
                        let guards = commands::extract_nil_guards(lhs);
                        let _ = self.cmd_generic_call_guarded(
                            &rhs_set,
                            None,
                            false,
                            Some(&guards.defined_when_true),
                        );
                        None
                    }
                    BinaryCommand::Or => {
                        let guards = commands::extract_nil_guards(lhs);
                        let _ = self.cmd_generic_call_guarded(
                            &rhs_set,
                            None,
                            false,
                            Some(&guards.defined_when_false),
                        );
                        None
                    }
                    BinaryCommand::Else => Some(self.cmd_b_else(&lhs_set, &rhs_set, source)),
                    BinaryCommand::Eq => {
                        self.cmd_eqx_count_lint(lhs, rhs, true);
                        self.cmd_eqx_type_check(
                            &debug_type,
                            source,
                            (lhs, &lhs_set),
                            (rhs, &rhs_set),
                        );
                        None
                    }
                    BinaryCommand::NotEq => {
                        self.cmd_eqx_count_lint(lhs, rhs, false);
                        self.cmd_eqx_type_check(
                            &debug_type,
                            source,
                            (lhs, &lhs_set),
                            (rhs, &rhs_set),
                        );
                        None
                    }
                    BinaryCommand::Greater => {
                        self.cmd_eqx_count_lint(lhs, rhs, false);
                        None
                    }
                    BinaryCommand::Named(named) => match named.to_ascii_lowercase().as_str() {
                        "set" | "pushback" | "pushbackunique" | "append" | "resize" | "insert"
                        | "deleteat" | "deleterange" => {
                            // these commands modify the LHS by lvalue, assume it is now a generic array
                            self.cmd_generic_modify_lvalue(lhs);
                            None
                        }
                        "params" => {
                            Some(self.cmd_generic_params(&rhs_set, &debug_type, source, Some(lhs)))
                        }
                        "call" => Some(
                            self.external_function_call(
                                Some(Argument {
                                    expression: lhs,
                                    set: &lhs_set,
                                }),
                                rhs,
                            )
                            .unwrap_or_else(|| {
                                self.cmd_generic_call(&rhs_set, Some((&OTHER_THIS, source)), false)
                            }),
                        ),
                        "spawn" => {
                            let _ = self.external_function_call(
                                Some(Argument {
                                    expression: lhs,
                                    set: &lhs_set,
                                }),
                                rhs,
                            );
                            self.external_new_scope(
                                &rhs_set
                                    .into_iter()
                                    .map(|gv| (gv, source.clone()))
                                    .collect::<Vec<_>>(),
                                &[],
                            );
                            None
                        }
                        "addpublicvariableeventhandler" => {
                            self.external_new_scope(
                                &rhs_set
                                    .into_iter()
                                    .map(|gv| (gv, source.clone()))
                                    .collect::<Vec<_>>(),
                                &[],
                            );
                            None
                        }
                        "exitwith" => {
                            let guards = commands::extract_if_nil_guards(lhs);
                            let returns = self.cmd_generic_call_guarded(
                                &rhs_set,
                                None,
                                false,
                                Some(&guards.defined_when_true),
                            );
                            self.add_returns(returns, source);
                            None
                        }
                        "do" => {
                            // from While, With, For, and Switch
                            // todo: handle switch return value
                            Some(self.cmd_b_do(&lhs_set, &rhs_set, true))
                        }
                        "from" | "to" | "step" => Some(self.cmd_b_from_chain(&lhs_set, &rhs_set)),
                        "then" => {
                            let guards = commands::extract_if_nil_guards(lhs);
                            Some(self.cmd_b_then(&rhs_set, &guards))
                        }
                        "foreach" | "foreachreversed" => {
                            let mut magic = vec![
                                ("_x", GameValue::get_array_value_type(&rhs_set)),
                                ("_forEachIndex", GameValue::Number(None)),
                            ];
                            if !rhs_set.iter().all(|gv| matches!(gv, GameValue::Array(..))) {
                                magic.push(("_y", GameValue::Anything));
                            }
                            Some(self.cmd_generic_call(&lhs_set, Some((&magic, source)), true))
                        }
                        "count" => {
                            let magic = vec![("_x", GameValue::get_array_value_type(&rhs_set))];
                            let _ = self.cmd_generic_call(&lhs_set, Some((&magic, source)), true);
                            None
                        }
                        "apply" => {
                            let mut magic = vec![("_x", GameValue::get_array_value_type(&lhs_set))];
                            if !lhs_set.iter().all(|gv| matches!(gv, GameValue::Array(..))) {
                                magic.push(("_y", GameValue::Anything));
                            }
                            let _ = self.cmd_generic_call(&rhs_set, Some((&magic, source)), true);
                            None
                        }
                        "findif" => {
                            let magic = vec![("_x", GameValue::get_array_value_type(&lhs_set))];
                            let _ = self.cmd_generic_call(&rhs_set, Some((&magic, source)), true);
                            None
                        }
                        "try" => {
                            let _ = self.cmd_generic_call(&rhs_set, None, false);
                            None
                        }
                        "catch" => {
                            let magic = vec![("_exception", GameValue::Anything)];
                            let _ = self.cmd_generic_call(&rhs_set, Some((&magic, source)), false);
                            None
                        }
                        "getordefaultcall" => Some(self.cmd_b_get_or_default_call(&rhs_set)),
                        "select" => Some(self.select_from_this(lhs, rhs).unwrap_or_else(|| {
                            self.cmd_b_select(&lhs_set, &rhs_set, &cmd_set, source)
                        })),
                        "addeventhandler"
                        | "addmpeventhandler"
                        | "ctrladdeventhandler"
                        | "displayaddeventhandler" => {
                            for possible in rhs_set {
                                let GameValue::Array(Some(gv_array), _) = possible else {
                                    continue;
                                };
                                self.event_handler(
                                    &EventHandlerNamespace::by_command(named),
                                    Some(&lhs_set),
                                    &gv_array,
                                    (0, 1),
                                    &[
                                        ("_thisEvent", GameValue::String(None)),
                                        ("_thisEventHandler", GameValue::Number(None)),
                                    ],
                                );
                            }
                            None
                        }
                        "getvariable" => self.cmd_b_getvariable(lhs, rhs),
                        _ => None,
                    },
                    _ => None,
                };
                command_return(cmd_set, return_set, source)
            }
            Expression::Code(statements) => {
                self.code_seen(expression);
                debug_type = format!("CODE:{}", statements.content().len());
                IndexSet::from([(
                    GameValue::Code(Some(expression.clone())),
                    statements.span().clone(),
                )])
            }
            Expression::ConsumableArray(_, _) => unreachable!(""),
        };
        #[cfg(debug_assertions)]
        trace!(
            "eval expression{}->{:?}",
            debug_type,
            possible_values
                .iter()
                .map(|(gv, _)| format!("{gv:?}"))
                .collect::<Vec<_>>()
        );
        #[allow(clippy::let_and_return)]
        possible_values
    }

    /// Evaluate statements in the current scope and return possible return values of last command
    fn eval_statements(&mut self, statements: &Statements, add_to_stack: bool) {
        if add_to_stack && statements.content().is_empty() {
            self.add_returns(
                IndexSet::from([GameValue::Nothing(NilSource::EmptyStack)]),
                statements.span(),
            );
        }
        for statement in statements.content() {
            let add_returns = add_to_stack && statements.content().last() == Some(statement);
            match statement {
                Statement::AssignGlobal(var, expression, source) => {
                    // x or _x
                    let mut possible_values = self
                        .eval_expression(expression)
                        .into_iter()
                        .map(|(gv, _)| gv)
                        .collect();
                    possible_values =
                        self.eval_check_bad_args("=", source, expression, possible_values);
                    self.var_assign(
                        var,
                        false,
                        possible_values,
                        VarSource::Assignment(
                            source.start..source.start + var.len(),
                            expression.span(),
                        ),
                    );
                    if add_returns {
                        self.add_returns(IndexSet::from([GameValue::Assignment]), source);
                    }
                }
                Statement::AssignLocal(var, expression, source) => {
                    // private _x
                    let mut possible_values = self
                        .eval_expression(expression)
                        .into_iter()
                        .map(|(gv, _)| gv)
                        .collect();
                    possible_values =
                        self.eval_check_bad_args("=", source, expression, possible_values);
                    self.var_assign(
                        var,
                        true,
                        possible_values,
                        VarSource::Assignment(
                            8 + source.start..8 + source.start + var.len(),
                            expression.span(),
                        ),
                    );
                    if add_returns {
                        self.add_returns(IndexSet::from([GameValue::Assignment]), source);
                    }
                }
                Statement::Expression(expression, source) => {
                    let returns = self.eval_expression(expression);
                    if let Expression::BinaryCommand(BinaryCommand::Named(cmd), lhs, _, _) =
                        expression
                        && cmd.eq_ignore_ascii_case("exitwith")
                    {
                        let guards = commands::extract_if_nil_guards(lhs);
                        self.seed_guarded_locals(&guards.defined_when_false);
                    }
                    if add_returns {
                        self.add_returns(returns.into_iter().map(|(gv, _)| gv).collect(), source);
                    }
                }
            }
        }
    }
}

#[must_use]
/// Run statements and return issues, and calls to check once every file is known
/// # Panics
pub fn run_processed(
    statements: &Statements,
    processed: &Processed,
    database: &Database,
) -> (Vec<Issue>, Vec<FunctionCall>) {
    static RE_IGNORE_VARIABLES: OnceLock<Regex> = OnceLock::new();
    static RE_IGNORE_VARIABLE_ENTRIES: OnceLock<Regex> = OnceLock::new();

    let inspector_config = database.inspector_config();
    let function_info =
        headers::extract_from_header(processed, inspector_config).map(|(_, function)| function);

    let mut ignored_vars = IndexSet::new();
    ignored_vars.insert("_this".to_ascii_lowercase());
    for var in [
        // from CfgFunctions
        "_fnc_scriptName",
        "_fnc_scriptNameParent",
        // Set by the engine when the file runs as an event handler, which a function file can't see
        "_thisEvent",
        "_thisEventHandler",
        "_thisArgs",
        "_thisScriptedEventHandler",
    ] {
        ignored_vars.insert(var.to_ascii_lowercase());
    }
    if let Some(config) = inspector_config {
        for var in config.ignored_variables() {
            ignored_vars.insert(var.to_ascii_lowercase());
        }
    }

    let re1 = RE_IGNORE_VARIABLES.get_or_init(|| {
        Regex::new(r"(?:\#pragma hemtt ignore_variables|\/\/ ?IGNORE_PRIVATE_WARNING) ?\[(.*)\]")
            .expect("regex ok")
    });
    let re2 =
        RE_IGNORE_VARIABLE_ENTRIES.get_or_init(|| Regex::new(r#""(.*?)""#).expect("regex ok"));
    for (_path, raw_source) in processed.sources() {
        for (_, [ignores]) in re1.captures_iter(raw_source).map(|c| c.extract()) {
            for (_, [var]) in re2.captures_iter(ignores).map(|c| c.extract()) {
                ignored_vars.insert(var.to_ascii_lowercase());
            }
        }
    }

    let mut inspector = Inspector::new(
        &ignored_vars,
        function_info,
        statements.code_strings(),
        database,
    );
    inspector.eval_statements(statements, true);
    let results = inspector.finish();
    // for ig in ignored_vars.clone() {
    //     if ig == "_this" || ig == "_fnc_scriptname" || ig == "_fnc_scriptnameparent" {
    //         continue;
    //     }
    //     let mut igtest = ignored_vars.clone();
    //     igtest.shift_remove(&ig);
    //     let mut inspector = Inspector::new(&igtest);
    //     inspector.eval_statements(statements, true, database);
    //     let test_issues = inspector.finish(database);
    //     let path = processed.sources();
    //     if test_issues.len() < issues.len() {
    //         println!(
    //             "in {:?}-{:?} and {} is undeeded [{}->{}]",
    //             path[0].0,
    //             path[path.len() - 1].0,
    //             ig,
    //             issues.len(),
    //             test_issues.len()
    //         );
    //     }
    // }
    #[allow(clippy::let_and_return)]
    results
}
