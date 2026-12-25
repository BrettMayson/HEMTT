//! Emulate how common external functions will handle code

use std::ops::Range;

use arma3_wiki::model::{EventHandlerNamespace, Function, OneOfValue, Param, Value};
use indexmap::IndexSet;

use crate::{
    Expression,
    analyze::inspector::{InvalidArgs, Issue, OTHER_THIS, VarSource},
};

use super::{Inspector, game_value::GameValue, project_functions::FunctionCall, values::Argument};

impl Inspector<'_> {
    /// Analyze external function calls in database, checking parameters
    #[must_use]
    pub fn external_function_call(
        &mut self,
        argument: Option<Argument>,
        rhs: &Expression,
    ) -> Option<IndexSet<GameValue>> {
        let Expression::Variable(ext_func, span) = rhs else {
            return None;
        };
        if ext_func.starts_with('_') {
            return None;
        }
        // without arguments the function gets the caller's `_this`
        let this;
        let argument = if argument.is_some() {
            argument
        } else if self.this_elements().is_some() {
            this = (
                Expression::Variable("_this".to_string(), span.clone()),
                self.var_retrieve("_this", span, true)
                    .into_iter()
                    .map(|(gv, _)| gv)
                    .collect::<IndexSet<_>>(),
            );
            Some(Argument {
                expression: &this.0,
                set: &this.1,
            })
        } else {
            None
        };
        let lhs = argument.map(|argument| argument.set);
        let ext_func_lower = ext_func.to_ascii_lowercase();
        if let Some(lhs) = lhs {
            self.external_check_code_usage(lhs, &ext_func_lower);
        }
        if let Some(lhs) = lhs
            && let Some(function) = self.database.checked_function(&ext_func_lower)
            && !function.syntax().is_empty()
        {
            let (is_match, expected) = match_arguments(function, lhs);
            if is_match {
                let syntaxes: Vec<_> = function
                    .syntax()
                    .iter()
                    .filter(|syntax| GameValue::match_set_to_param(lhs, syntax.right()).0)
                    .collect();
                self.check_values(ext_func, function.since(), &syntaxes, None, argument, span);
            } else {
                self.error_insert(Issue::InvalidArgs {
                    command: ext_func.clone(),
                    span: span.clone(),
                    variant: InvalidArgs::FuncTypeNotExpected {
                        expected: expected.into_iter().collect(),
                        found: lhs.iter().cloned().collect(),
                        span: span.clone(),
                    },
                });
            }
        }
        if let Some(lhs) = lhs
            && self.database.may_be_checked_in_project(&ext_func_lower)
        {
            self.call_insert(FunctionCall::new(ext_func_lower, span.clone(), lhs));
        }
        // the documented return types of mods are too often wrong to build on
        None
    }

    /// Check usage of code blocks in external functions (e.g. `cba_fnc_execNextFrame`)
    fn external_check_code_usage(&mut self, lhs: &IndexSet<GameValue>, ext_func_lower: &str) {
        for possible in lhs {
            match possible {
                GameValue::Code(Some(statements)) if ext_func_lower == "cba_fnc_directcall" => {
                    self.external_current_scope(
                        &vec![(GameValue::Code(Some(statements.clone())), statements.span())],
                        &vec![],
                    );
                }
                GameValue::Array(Some(gv_array), _) => match ext_func_lower {
                    // Functions that will run in existing scope
                    "cba_fnc_hasheachpair" | "cba_fnc_hashfilter" if gv_array.len() > 1 => {
                        self.external_current_scope(
                            &gv_array[1],
                            &vec![
                                ("_key", GameValue::Anything),
                                ("_value", GameValue::Anything),
                            ],
                        );
                    }
                    "cba_fnc_filter"
                    | "cba_fnc_select"
                    | "cba_fnc_reject"
                    | "bis_fnc_conditionalselect"
                        if gv_array.len() > 1 =>
                    {
                        self.external_current_scope(
                            &gv_array[1],
                            &vec![("_x", GameValue::Anything)],
                        );
                    }
                    "cba_fnc_inject" if gv_array.len() > 2 => {
                        self.external_current_scope(
                            &gv_array[2],
                            &vec![
                                ("_x", GameValue::Anything),
                                ("_accumulator", GameValue::Anything),
                            ],
                        );
                    }
                    "bis_fnc_sortby" if gv_array.len() > 2 => {
                        // [array, inputs, algorithm, order, filter], the inputs are _input0, _input1, ...
                        let mut magic = vec![("_x", GameValue::Anything)];
                        for input in [
                            "_input0", "_input1", "_input2", "_input3", "_input4", "_input5",
                            "_input6", "_input7", "_input8", "_input9",
                        ] {
                            magic.push((input, GameValue::Anything));
                        }
                        self.external_current_scope(&gv_array[2], &magic);
                        if gv_array.len() > 4 {
                            self.external_current_scope(
                                &gv_array[4],
                                &vec![("_x", GameValue::Anything)],
                            );
                        }
                    }
                    "cba_fnc_directcall" if !gv_array.is_empty() => {
                        self.external_current_scope(&gv_array[0], &vec![]);
                    }
                    "ace_common_fnc_cachedcall" if gv_array.len() > 1 => {
                        self.external_current_scope(&gv_array[1], &vec![]);
                    }
                    // Functions that will start in a new scope
                    "ace_interact_menu_fnc_createaction" => {
                        for index in 3..=5 {
                            if gv_array.len() > index {
                                self.external_new_scope(
                                    &gv_array[index],
                                    &vec![
                                        ("_target", GameValue::Object),
                                        ("_player", GameValue::Object),
                                        ("_actionParams", GameValue::Anything),
                                    ],
                                );
                            }
                        }
                    }
                    "cba_fnc_addperframehandler"
                    | "cba_fnc_waitandexecute"
                    | "cba_fnc_execnextframe"
                        if !gv_array.is_empty() =>
                    {
                        self.external_new_scope(&gv_array[0], &vec![]);
                    }
                    "cba_fnc_addeventhandler" | "cba_fnc_addplayereventhandler"
                        if gv_array.len() > 1 =>
                    {
                        self.external_new_scope(
                            &gv_array[1],
                            &vec![
                                ("_thisType", GameValue::String(None)),
                                ("_thisId", GameValue::Number(None)),
                            ],
                        );
                    }
                    "cba_fnc_waituntilandexecute" if !gv_array.is_empty() => {
                        // condition, statement and timeout code all run later
                        for index in [0, 1, 4] {
                            if gv_array.len() > index {
                                self.external_new_scope(&gv_array[index], &vec![]);
                            }
                        }
                    }
                    "bis_fnc_addscriptedeventhandler" if gv_array.len() > 2 => {
                        self.external_new_scope(
                            &gv_array[2],
                            &vec![("_thisScriptedEventHandler", GameValue::Number(None))],
                        );
                    }
                    "zen_dialog_fnc_create" if gv_array.len() > 2 => {
                        for index in [2, 3] {
                            if gv_array.len() > index {
                                self.external_new_scope(&gv_array[index], &vec![]);
                            }
                        }
                    }
                    "cba_fnc_addclasseventhandler" => {
                        self.event_handler(
                            &[EventHandlerNamespace::Standard],
                            None,
                            gv_array,
                            (1, 2),
                            &[],
                        );
                    }
                    "zen_custom_modules_fnc_register" if gv_array.len() > 2 => {
                        self.external_new_scope(&gv_array[2], &vec![]);
                    }
                    "cba_fnc_addbiseventhandler" if gv_array.len() > 2 => {
                        let target = gv_array[0].iter().map(|(gv, _)| gv.clone()).collect();
                        self.event_handler(
                            &[
                                EventHandlerNamespace::Standard,
                                EventHandlerNamespace::Projectile,
                                EventHandlerNamespace::Group,
                                EventHandlerNamespace::UserInterface,
                                EventHandlerNamespace::Mission,
                            ],
                            Some(&target),
                            gv_array,
                            (1, 2),
                            &[
                                ("_thisType", GameValue::String(None)),
                                ("_thisId", GameValue::Number(None)),
                                ("_thisFnc", GameValue::Code(None)),
                                ("_thisArgs", GameValue::Anything),
                            ],
                        );
                    }
                    "cba_fnc_addeventhandlerargs" if gv_array.len() > 1 => {
                        self.external_new_scope(
                            &gv_array[1],
                            &vec![
                                ("_thisType", GameValue::String(None)),
                                ("_thisId", GameValue::Number(None)),
                                ("_thisFnc", GameValue::Code(None)),
                                ("_thisArgs", GameValue::Anything),
                            ],
                        );
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    pub fn external_new_scope(
        &mut self,
        code_arg: &Vec<(GameValue, Range<usize>)>,
        vars: &Vec<(&str, GameValue)>,
    ) {
        for (element, _) in code_arg {
            let GameValue::Code(Some(expression)) = element else {
                continue;
            };
            let Expression::Code(statements) = expression else {
                continue;
            };
            self.scope_push(false, None);
            let stack_index = self.stack_push(Some(expression), false);
            if stack_index.is_some() {
                // prevent infinite recursion
                for (var, value) in vars {
                    self.var_assign(
                        var,
                        true,
                        IndexSet::from([value.clone()]),
                        VarSource::Ignore,
                    );
                }
                self.eval_statements(statements, false);
                let _ = self.stack_pop(stack_index);
            }
            self.scope_pop();
        }
    }
    fn external_current_scope(
        &mut self,
        code_arg: &Vec<(GameValue, Range<usize>)>,
        vars: &Vec<(&str, GameValue)>,
    ) {
        for (element, _) in code_arg {
            let GameValue::Code(Some(expression)) = element else {
                continue;
            };
            let Expression::Code(statements) = expression else {
                continue;
            };
            let stack_index = self.stack_push(Some(expression), false);
            if stack_index.is_none() {
                continue;
            }
            for (var, value) in OTHER_THIS.iter().chain(vars) {
                self.var_assign(
                    var,
                    true,
                    IndexSet::from([value.clone()]),
                    VarSource::Ignore,
                );
            }
            self.eval_statements(statements, true);
            let _ = self.stack_pop(stack_index);
        }
    }
}

/// Check the arguments of a call against every documented way to call a function
/// returns the expected types
pub(super) fn match_arguments(
    function: &Function,
    arguments: &IndexSet<GameValue>,
) -> (bool, IndexSet<GameValue>) {
    let mut expected = IndexSet::new();
    for syntax in function.syntax() {
        let mut right = syntax.right().cloned().map(widen_namespaces);
        if takes_mission_namespace(function.name()) {
            right = right.map(with_namespace);
        }
        let (is_match, expected_array) = GameValue::match_set_to_param(arguments, right.as_ref());
        if is_match {
            return (true, IndexSet::new());
        }
        expected.extend(expected_array);
        // `params` takes a single argument without an array: `_unit call ace_common_fnc_isPlayer`
        if let Some(Param::Array(params)) = &right
            && let Some((first, rest)) = params.split_first()
            && rest.iter().all(GameValue::can_omit)
        {
            let (is_match, expected_single) = GameValue::match_set_to_param(arguments, Some(first));
            if is_match {
                return (true, IndexSet::new());
            }
            if !arguments
                .iter()
                .all(|gv| matches!(gv, GameValue::Array(..)))
            {
                expected.extend(expected_single);
            }
        }
        // and the other way around, `[_unit]` where only `_unit` is documented
        if let Some(Param::Item(_)) = &right {
            let (is_match, _) = GameValue::match_set_to_elements(arguments, right.as_slice());
            if is_match {
                return (true, IndexSet::new());
            }
        }
    }
    (false, expected)
}

/// If the function takes `missionNamespace` where the wiki only has an object.
///
/// The virtual cargo of `missionNamespace` is what every arsenal has, the arsenal of the game gets it
/// with `missionNamespace call BIS_fnc_getVirtualItemCargo`.
fn takes_mission_namespace(function: &str) -> bool {
    let function = function.to_ascii_lowercase();
    ["get", "add", "remove"].iter().any(|action| {
        function
            .strip_prefix("bis_fnc_")
            .and_then(|name| name.strip_prefix(action))
            .is_some_and(|name| name.starts_with("virtual") && name.ends_with("cargo"))
    })
}

/// Lets the first argument be a namespace, if it is an object
fn with_namespace(param: Param) -> Param {
    match param {
        Param::Item(mut item) if item.typ == Value::Object => {
            item.typ = one_of(&[Value::Object, Value::Namespace]);
            Param::Item(item)
        }
        Param::Array(mut params) => {
            if !params.is_empty() {
                let first = with_namespace(params.remove(0));
                params.insert(0, first);
            }
            Param::Array(params)
        }
        param => param,
    }
}

fn one_of(types: &[Value]) -> Value {
    Value::OneOf(
        types
            .iter()
            .map(|typ| OneOfValue {
                typ: typ.clone(),
                desc: None,
                since: None,
            })
            .collect(),
    )
}

/// Functions documented to take a namespace take anything that has variables
fn widen_namespaces(param: Param) -> Param {
    match param {
        Param::Item(mut item) if item.typ == Value::Namespace => {
            item.typ = one_of(&[
                Value::Namespace,
                Value::Object,
                Value::Group,
                Value::Location,
                Value::Control,
                Value::Display,
                Value::TeamMember,
                Value::Task,
            ]);
            Param::Item(item)
        }
        Param::Item(item) => Param::Item(item),
        Param::Array(params) => Param::Array(params.into_iter().map(widen_namespaces).collect()),
        Param::Infinite(params) => {
            Param::Infinite(params.into_iter().map(widen_namespaces).collect())
        }
    }
}
