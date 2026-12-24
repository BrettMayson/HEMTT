//! Emulates engine commands

use std::{ops::Range, vec};

use arma3_wiki::model::Param;
use indexmap::IndexSet;

use crate::{
    BinaryCommand, Expression, NularCommand, Statement, UnaryCommand,
    analyze::inspector::{
        InvalidArgs, Issue, OTHER_THIS, VarSource,
        game_value::{FlagType, NilSource},
    },
    parser::code_strings::{Runs, code_arguments},
};

use super::{Inspector, game_value::GameValue};

type MagicVars<'a> = (&'a [(&'a str, GameValue)], &'a Range<usize>);

#[derive(Default)]
pub(super) struct NilGuards {
    pub(super) defined_when_true: IndexSet<String>,
    pub(super) defined_when_false: IndexSet<String>,
}

pub(super) fn extract_nil_guards(expr: &Expression) -> NilGuards {
    match expr {
        Expression::Code(stmts) => {
            if let [Statement::Expression(inner, _)] = stmts.content() {
                extract_nil_guards(inner)
            } else {
                NilGuards::default()
            }
        }
        Expression::UnaryCommand(UnaryCommand::Named(cmd), operand, _)
            if cmd.eq_ignore_ascii_case("isnil") =>
        {
            let var_opt = match operand.as_ref() {
                Expression::String(var, _, _) if var.starts_with('_') => {
                    Some(var.to_ascii_lowercase())
                }
                Expression::Code(stmts) => match stmts.content() {
                    [Statement::Expression(Expression::Variable(var, _), _)]
                        if var.starts_with('_') =>
                    {
                        Some(var.to_ascii_lowercase())
                    }
                    _ => None,
                },
                _ => None,
            };
            let mut guards = NilGuards::default();
            if let Some(var) = var_opt {
                guards.defined_when_false.insert(var);
            }
            guards
        }
        Expression::UnaryCommand(UnaryCommand::Not, inner, _) => {
            let inner_guards = extract_nil_guards(inner);
            NilGuards {
                defined_when_true: inner_guards.defined_when_false,
                defined_when_false: inner_guards.defined_when_true,
            }
        }
        Expression::UnaryCommand(UnaryCommand::Named(cmd), inner, _)
            if cmd.eq_ignore_ascii_case("not") =>
        {
            let inner_guards = extract_nil_guards(inner);
            NilGuards {
                defined_when_true: inner_guards.defined_when_false,
                defined_when_false: inner_guards.defined_when_true,
            }
        }
        Expression::BinaryCommand(BinaryCommand::And, lhs, rhs, _) => {
            let mut left = extract_nil_guards(lhs);
            let right = extract_nil_guards(rhs);
            left.defined_when_true.extend(right.defined_when_true);
            left.defined_when_false
                .retain(|v| right.defined_when_false.contains(v));
            left
        }
        Expression::BinaryCommand(BinaryCommand::Or, lhs, rhs, _) => {
            let mut left = extract_nil_guards(lhs);
            let right = extract_nil_guards(rhs);
            left.defined_when_true
                .retain(|v| right.defined_when_true.contains(v));
            left.defined_when_false.extend(right.defined_when_false);
            left
        }
        _ => NilGuards::default(),
    }
}

pub(super) fn extract_if_nil_guards(lhs: &Expression) -> NilGuards {
    if let Expression::UnaryCommand(UnaryCommand::Named(cmd), cond, _) = lhs
        && cmd.eq_ignore_ascii_case("if")
    {
        extract_nil_guards(cond)
    } else {
        NilGuards::default()
    }
}

impl Inspector<'_> {
    pub fn cmd_n_private_all(&mut self) {
        if let Some(top) = self.active_scope().private_all.last_mut() {
            *top = true;
        }
    }

    pub(super) fn seed_guarded_locals(&mut self, guarded: &IndexSet<String>) {
        for var in guarded {
            if !self.is_local_defined(var) {
                self.var_assign(
                    var,
                    true,
                    IndexSet::from([GameValue::Anything]),
                    VarSource::Ignore,
                );
            }
        }
    }

    pub fn cmd_u_create_hashmap_object(
        &mut self,
        rhs: &IndexSet<GameValue>,
        source: &Range<usize>,
    ) {
        for possible in rhs {
            let GameValue::Array(Some(outer), _) = possible else {
                continue;
            };
            let Some(class_def) = outer.first() else {
                continue;
            };
            let ctor_this = match outer.get(1).map(Vec::as_slice) {
                Some([(gv, _)]) if !gv.is_poison_nil() => gv.clone(),
                _ => GameValue::Anything,
            };
            self.inspect_hashmap_object_decl(class_def, &ctor_this, source, 0);
        }
    }

    fn inspect_hashmap_object_decl(
        &mut self,
        decls: &[(GameValue, Range<usize>)],
        ctor_this: &GameValue,
        source: &Range<usize>,
        depth: usize,
    ) {
        if depth >= 8 {
            return;
        }
        for (gv, _) in decls {
            let GameValue::Array(Some(entries), _) = gv else {
                continue;
            };
            for entry_gvs in entries {
                for (entry_gv, _) in entry_gvs {
                    let GameValue::Array(Some(pair), _) = entry_gv else {
                        continue;
                    };
                    if pair.first().is_some_and(|first| {
                        first
                            .iter()
                            .any(|(g, _)| matches!(g, GameValue::Array(Some(_), _)))
                    }) {
                        self.inspect_hashmap_object_decl(entry_gvs, ctor_this, source, depth + 1);
                        continue;
                    }
                    if pair.len() < 2 {
                        continue;
                    }
                    let key_str = pair[0].iter().find_map(|(k, _)| match k {
                        GameValue::String(Some(Expression::String(s, _, _))) => Some(s.as_ref()),
                        _ => None,
                    });
                    if let Some(key) = key_str {
                        if key.eq_ignore_ascii_case("#base") {
                            self.inspect_hashmap_object_decl(
                                &pair[1],
                                ctor_this,
                                source,
                                depth + 1,
                            );
                            continue;
                        }
                        if key.eq_ignore_ascii_case("#create") {
                            let code_set: IndexSet<GameValue> = pair[1]
                                .iter()
                                .filter_map(|(v, _)| match v {
                                    GameValue::Code(Some(_)) => Some(v.clone()),
                                    _ => None,
                                })
                                .collect();
                            if !code_set.is_empty() {
                                let magic =
                                    [("_self", GameValue::HashMap), ("_this", ctor_this.clone())];
                                let _ =
                                    self.cmd_generic_call(&code_set, Some((&magic, source)), false);
                            }
                            continue;
                        }
                    }
                    self.external_new_scope_with_source(
                        &pair[1],
                        &[("_self", GameValue::HashMap)],
                        &VarSource::Magic(source.clone()),
                    );
                }
            }
        }
    }

    #[must_use]
    pub fn cmd_u_private(&mut self, rhs: &IndexSet<GameValue>) -> IndexSet<GameValue> {
        fn push_var(s: &mut Inspector, var: &str, source: &Range<usize>) {
            if s.ignored_vars.contains(&var.to_ascii_lowercase()) {
                s.var_assign(
                    var,
                    true,
                    IndexSet::from([GameValue::Anything]),
                    VarSource::Ignore,
                );
            } else {
                s.var_assign(
                    var,
                    true,
                    IndexSet::from([GameValue::Nothing(NilSource::PrivateArray)]),
                    VarSource::PrivateCmd(source.clone()),
                );
            }
        }
        for possible in rhs {
            if let GameValue::Array(Some(gv_array), _) = possible {
                for gv_index in gv_array {
                    for element in gv_index {
                        let (GameValue::String(Some(Expression::String(var, source, _))), _) =
                            element
                        else {
                            continue;
                        };
                        if var.is_empty() {
                            continue;
                        }
                        push_var(self, var, source);
                    }
                }
            }
            if let GameValue::String(Some(Expression::String(var, source, _))) = possible {
                if var.is_empty() {
                    continue;
                }
                push_var(self, var, source);
            }
        }
        IndexSet::new()
    }
    #[must_use]
    /// # Panics
    pub fn cmd_generic_params(
        &mut self,
        rhs: &IndexSet<GameValue>,
        debug_type: &str,
        source: &Range<usize>,
        lhs: Option<&Expression>,
    ) -> IndexSet<GameValue> {
        let mut error_type = None;
        // the types of what an event handler is given
        let this = if lhs.is_none_or(|lhs| {
            matches!(lhs, Expression::Variable(name, _) if name.eq_ignore_ascii_case("_this"))
        }) {
            self.this_elements()
        } else {
            None
        };
        // get header for type defaults
        let header = if lhs.is_none()
            && this.is_none()
            && self.in_primary_scope()
            && let Some(self_header) = &self.function_info
        {
            Some(self_header.clone())
        } else {
            None
        };

        for possible in rhs {
            let GameValue::Array(Some(gv_array), _) = possible else {
                continue;
            };

            for (i, gv_index) in gv_array.iter().enumerate() {
                let set_from_header = header
                    .as_ref()
                    .and_then(|h| h.syntax().first()?.right())
                    .and_then(|right| match right {
                        Param::Array(params) => params.get(i),
                        _ => None,
                    })
                    .map(|p| GameValue::from_wiki_value(&p.as_value(), NilSource::Generic));
                let set_from_this = this.as_ref().and_then(|this| this.get(i));
                for (element, element_span) in gv_index {
                    match element {
                        GameValue::Anything | GameValue::Array(None, _) => {}
                        GameValue::String(_) => {
                            if let Some(error) = self.cmd_generic_params_element(
                                &[vec![(element.clone(), element_span.clone())]], // put it in a dummy
                                set_from_header.as_ref(),
                                set_from_this,
                            ) {
                                error_type = Some(error);
                            }
                        }
                        GameValue::Array(Some(arg_array), _) => {
                            if let Some(error) = self.cmd_generic_params_element(
                                arg_array,
                                set_from_header.as_ref(),
                                set_from_this,
                            ) {
                                error_type = Some(error);
                            }
                        }

                        _ => {
                            error_type = Some(InvalidArgs::TypeNotExpected {
                                expected: vec![
                                    GameValue::String(None),
                                    GameValue::Array(None, None),
                                ],
                                found: vec![element.clone()],
                                span: element_span.clone(),
                            });
                        }
                    }
                }
            }
        }
        if let Some(error) = error_type {
            self.error_insert(Issue::InvalidArgs {
                command: debug_type.to_string(),
                variant: error,
                span: source.clone(),
            });
        }
        IndexSet::from([GameValue::Boolean(None)])
    }

    pub fn cmd_generic_params_element(
        &mut self,
        element: &[Vec<(GameValue, Range<usize>)>],
        header_defaults: Option<&IndexSet<GameValue>>,
        passed: Option<&IndexSet<GameValue>>,
    ) -> Option<InvalidArgs> {
        /// get generic params and optionally check that they match header
        fn match_defaults_to_header(
            var_types: &mut IndexSet<GameValue>,
            input: &[(GameValue, Range<usize>)],
            header_defaults: Option<&IndexSet<GameValue>>,
        ) -> Option<InvalidArgs> {
            let mut error_type = None;
            for (v, v_span) in input {
                let vg = v.make_generic();
                if let Some(header_defaults) = header_defaults
                    && !(header_defaults
                        .iter()
                        .any(|hd| GameValue::match_values(&vg, hd)))
                {
                    error_type = Some(InvalidArgs::ExpectedDifferentTypeHeader {
                        expected: header_defaults.iter().cloned().collect(),
                        found: vec![vg.clone()],
                        span: v_span.clone(),
                    });
                }
                var_types.insert(vg);
            }
            error_type
        }
        if element.is_empty() || element[0].is_empty() {
            return None;
        }
        let mut error_type = None;
        let (value, _) = &element[0][0];
        match value {
            GameValue::String(None) | GameValue::Anything => {}
            GameValue::String(Some(Expression::String(var_name, span, _))) => {
                if var_name.is_empty() {
                    return None;
                }
                let mut var_types = IndexSet::new();
                if element.len() > 2 {
                    for (type_p, type_p_span) in &element[2] {
                        match type_p {
                            GameValue::Array(Some(type_array), _) => {
                                for type_i in type_array {
                                    if let Some(type_error) = match_defaults_to_header(
                                        &mut var_types,
                                        type_i,
                                        header_defaults,
                                    ) {
                                        error_type = Some(type_error);
                                    }
                                }
                            }
                            GameValue::Array(None, _) | GameValue::Anything => {}
                            _ => {
                                error_type = Some(InvalidArgs::TypeNotExpected {
                                    expected: vec![GameValue::Array(None, None)],
                                    found: vec![type_p.clone()],
                                    span: type_p_span.clone(),
                                });
                            }
                        }
                    }
                }
                if let Some(header_defaults) = header_defaults {
                    var_types.extend(header_defaults.iter().cloned());
                }
                if var_types.is_empty() {
                    var_types.insert(GameValue::Anything);
                }
                // types in the code are more specific, or what the author knows better
                let passed = passed.filter(|_| element.len() < 3);
                // Add the default value to types
                // It would be nice to move this above the is_empty check but not always safe
                // ie: assume `params ["_z", ""]` is type string, but this is not guaranteed
                if element.len() > 1 && !element[1].is_empty() {
                    let mut default_value = element[1][0].0.clone();
                    // if default value is `{}` then just make it generic so it doesn't return nil
                    if let GameValue::Code(Some(Expression::Code(statements))) = &default_value
                        && statements.content().is_empty()
                    {
                        default_value = GameValue::Code(None);
                    }
                    // Verify that the default value matches one of the types
                    if !(matches!(default_value, GameValue::Anything)
                        || matches!(default_value, GameValue::Nothing(NilSource::ExplicitNil))
                        || var_types.iter().any(|t| {
                            matches!(t, GameValue::Anything) || t == &default_value.make_generic()
                        }))
                    {
                        error_type = Some(InvalidArgs::DefaultDifferentType {
                            expected: var_types.iter().cloned().collect(),
                            found: vec![default_value.clone()],
                            span: element[1][0].1.clone(),
                            // element[2] could be missing if expected are from header
                            default: if element.len() > 2 && !element[2].is_empty() {
                                Some(
                                    (element[2].first().map_or_default(|(_, s)| s.clone()).start)
                                        ..(element[2]
                                            .last()
                                            .map_or_default(|(_, s)| s.clone())
                                            .end),
                                )
                            } else {
                                None
                            },
                        });
                    }
                    var_types.insert(default_value);
                }
                if let Some(passed) = passed {
                    // always given, the default is for calling the same code in another way
                    var_types.swap_remove(&GameValue::Anything);
                    var_types.extend(passed.iter().cloned());
                }
                self.var_assign(
                    var_name.as_ref(),
                    true,
                    var_types,
                    VarSource::Params(span.clone()),
                );
            }
            _ => {
                error_type = Some(InvalidArgs::TypeNotExpected {
                    expected: vec![GameValue::String(None)],
                    found: vec![element[0][0].0.clone()],
                    span: element[0][0].1.clone(),
                });
            }
        }
        error_type
    }
    #[must_use]
    pub fn cmd_generic_call(
        &mut self,
        code_possibilities: &IndexSet<GameValue>,
        magic_opt: Option<MagicVars>,
        is_loop: bool,
    ) -> IndexSet<GameValue> {
        self.cmd_generic_call_guarded(code_possibilities, magic_opt, is_loop, None)
    }

    #[must_use]
    pub(super) fn cmd_generic_call_guarded(
        &mut self,
        code_possibilities: &IndexSet<GameValue>,
        magic_opt: Option<MagicVars>,
        is_loop: bool,
        guarded_locals: Option<&IndexSet<String>>,
    ) -> IndexSet<GameValue> {
        let mut return_value = IndexSet::new();
        for possible in code_possibilities {
            if let GameValue::Flag(
                FlagType::FromProfilenamespace(source, var)
                | FlagType::FromUinamespace(source, var),
            ) = possible
            {
                self.error_insert(Issue::CallingUserCode {
                    span: source.span(),
                    var: var.clone(),
                    saved: matches!(
                        possible,
                        GameValue::Flag(FlagType::FromProfilenamespace(..))
                    ),
                });
            }
            let GameValue::Code(Some(expression)) = possible else {
                return_value.insert(GameValue::Anything);
                continue;
            };
            let Expression::Code(statements) = expression else {
                return_value.insert(GameValue::Anything);
                continue;
            };
            let stack_index = self.stack_push(Some(expression), is_loop);
            if stack_index.is_none() {
                return_value.insert(GameValue::Anything);
                continue;
            }
            if let Some((vars, source)) = magic_opt {
                for (var, value) in vars {
                    self.var_assign(
                        var,
                        true,
                        IndexSet::from([value.clone()]),
                        VarSource::Magic(source.clone()),
                    );
                }
            }
            if let Some(guarded) = guarded_locals {
                self.seed_guarded_locals(guarded);
            }
            self.eval_statements(statements, true);
            return_value.extend(self.stack_pop(stack_index));
        }
        if is_loop {
            // repeat the loop, but with error suppression off
            return self.cmd_generic_call_guarded(
                code_possibilities,
                magic_opt,
                false,
                guarded_locals,
            );
        }
        return_value
    }
    #[must_use]
    pub fn cmd_b_do(
        &mut self,
        lhs: &IndexSet<GameValue>,
        rhs: &IndexSet<GameValue>,
        check_loop: bool,
    ) -> IndexSet<GameValue> {
        let mut return_value = IndexSet::new();
        let is_loop = check_loop
            && lhs
                .iter()
                .any(|p| matches!(p, GameValue::ForType(_)) || matches!(p, GameValue::WhileType));
        for possible in rhs {
            let GameValue::Code(Some(expression)) = possible else {
                return_value.insert(GameValue::Anything);
                continue;
            };
            let Expression::Code(statements) = expression else {
                return_value.insert(GameValue::Anything);
                continue;
            };
            let stack_index = self.stack_push(Some(expression), is_loop);
            if stack_index.is_none() {
                return_value.insert(GameValue::Anything);
                continue;
            }
            let is_switch = lhs.iter().any(|p| matches!(p, GameValue::SwitchType));
            let add_switch_nil = is_switch && !statements.content().iter().any(|s| matches!(s, Statement::Expression(Expression::UnaryCommand(UnaryCommand::Named(name), _, _), _) if name.eq_ignore_ascii_case("default")));
            let mut do_run = false;
            for possible in lhs {
                match possible {
                    GameValue::ForType(option) => {
                        let Some(for_args_array) = option else {
                            continue;
                        };
                        do_run = true;
                        for stage in for_args_array {
                            match stage {
                                Expression::String(var, source, _) => {
                                    self.var_assign(
                                        var.as_ref(),
                                        true,
                                        IndexSet::from([GameValue::Number(None)]),
                                        VarSource::ForLoop(source.clone()),
                                    );
                                }
                                Expression::Code(stage_statement) => {
                                    self.code_used(stage);
                                    self.eval_statements(stage_statement, false);
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {
                        do_run = true;
                    }
                }
            }
            if do_run {
                self.eval_statements(statements, !is_switch);
            }
            return_value.extend(self.stack_pop(stack_index));
            if add_switch_nil {
                return_value.insert(GameValue::Nothing(NilSource::SwitchWithoutDefault));
            }
        }
        if is_loop {
            // repeat the loop, but with error suppression off
            return self.cmd_b_do(lhs, rhs, false);
        }
        return_value
    }
    #[must_use]
    pub fn cmd_for(&mut self, rhs: &IndexSet<GameValue>) -> IndexSet<GameValue> {
        let mut return_value = IndexSet::new();
        for possible in rhs {
            let mut possible_array = Vec::new();
            match possible {
                GameValue::String(option) => {
                    let Some(expression) = option else {
                        return_value.insert(GameValue::ForType(None));
                        continue;
                    };
                    possible_array.push(expression.clone());
                }
                GameValue::Array(option, _) => {
                    let Some(for_stages) = option else {
                        return_value.insert(GameValue::ForType(None));
                        continue;
                    };
                    for stage in for_stages {
                        for (gv, _) in stage {
                            let GameValue::Code(Some(expression)) = gv else {
                                continue;
                            };
                            possible_array.push(expression.clone());
                        }
                    }
                }
                _ => {}
            }
            if possible_array.is_empty() {
                return_value.insert(GameValue::ForType(None));
            } else {
                return_value.insert(GameValue::ForType(Some(possible_array)));
            }
        }
        return_value
    }
    #[must_use]
    /// for (from, to, step) chained commands
    pub fn cmd_b_from_chain(
        &self,
        lhs: &IndexSet<GameValue>,
        _rhs: &IndexSet<GameValue>,
    ) -> IndexSet<GameValue> {
        lhs.clone()
    }
    #[must_use]
    pub fn cmd_u_is_nil(&mut self, rhs: &IndexSet<GameValue>) -> IndexSet<GameValue> {
        let mut non_string = false;
        for possible in rhs {
            let GameValue::String(possible) = possible else {
                non_string = true;
                continue;
            };
            let Some(expression) = possible else {
                continue;
            };
            let Expression::String(var, _, _) = expression else {
                continue;
            };
            let _ = self.var_retrieve(var, &expression.span(), true);
        }
        if non_string {
            self.in_is_nil_depth += 1;
            let _ = self.cmd_generic_call(rhs, Some((&OTHER_THIS, &(0..0))), false);
            self.in_is_nil_depth -= 1;
        }
        IndexSet::from([GameValue::Boolean(None)])
    }
    #[must_use]
    pub(super) fn cmd_b_then(
        &mut self,
        rhs_set: &IndexSet<GameValue>,
        guards: &NilGuards,
    ) -> IndexSet<GameValue> {
        let mut return_value = IndexSet::new();
        for possible in rhs_set {
            match possible {
                GameValue::Code(Some(Expression::Code(_statements))) => {
                    return_value.extend(self.cmd_generic_call_guarded(
                        &IndexSet::from([possible.clone()]),
                        None,
                        false,
                        Some(&guards.defined_when_true),
                    ));
                    // if without else branch, add a possible nil result in addition to then-branch results
                    return_value.insert(GameValue::Nothing(NilSource::IfWithoutElse));
                }
                GameValue::Array(Some(gv_array), _) => {
                    let sets_vec: Vec<IndexSet<GameValue>> = gv_array
                        .iter()
                        .enumerate()
                        .map(|(idx, gv_index)| {
                            let guarded = match idx {
                                0 => Some(&guards.defined_when_true),
                                1 => Some(&guards.defined_when_false),
                                _ => None,
                            };
                            let mut set = IndexSet::new();
                            for (element, _element_span) in gv_index {
                                if let GameValue::Code(Some(expression)) = element {
                                    set.extend(self.cmd_generic_call_guarded(
                                        &IndexSet::from([GameValue::Code(Some(
                                            expression.clone(),
                                        ))]),
                                        None,
                                        false,
                                        guarded,
                                    ));
                                }
                            }
                            set
                        })
                        .collect();
                    let (matched, merged) = GameValue::check_match_and_merge(sets_vec);
                    if !matched {
                        return_value.insert(GameValue::Flag(FlagType::MismatchedTypes));
                    }
                    return_value.extend(merged);
                }
                _ => {
                    return_value.insert(GameValue::Anything);
                }
            }
        }
        return_value
    }
    #[must_use]
    /// Generate an else array
    pub fn cmd_b_else(
        &self,
        lhs: &IndexSet<GameValue>,
        rhs: &IndexSet<GameValue>,
        source: &Range<usize>,
    ) -> IndexSet<GameValue> {
        let gvs = vec![
            lhs.iter().map(|gv| (gv.clone(), source.clone())).collect(),
            rhs.iter().map(|gv| (gv.clone(), source.clone())).collect(),
        ];
        IndexSet::from([GameValue::Array(Some(gvs), None)])
    }
    #[must_use]
    pub fn cmd_b_get_or_default_call(&mut self, rhs: &IndexSet<GameValue>) -> IndexSet<GameValue> {
        let mut possible_code = IndexSet::new();
        for possible_outer in rhs {
            let GameValue::Array(Some(gv_array), _) = possible_outer else {
                continue;
            };
            if gv_array.len() < 2 {
                continue;
            }
            possible_code.extend(gv_array[1].iter().map(|(gv, _)| gv.clone()));
        }
        let _ = self.cmd_generic_call(&possible_code, Some((&OTHER_THIS, &(0..0))), false);
        IndexSet::from([GameValue::Anything])
    }
    /// The code in a string, if it was passed to a command that runs it
    pub(super) fn code_of_string(&mut self, value: &GameValue) -> Option<Expression> {
        let GameValue::String(Some(Expression::String(_, span, _))) = value else {
            return None;
        };
        let code = self.code_strings.get(span).cloned()?;
        self.code_seen(&code);
        Some(code)
    }

    /// What `compile` returns, if the string is known
    pub(super) fn code_of_value(
        &mut self,
        values: &IndexSet<GameValue>,
    ) -> Option<IndexSet<GameValue>> {
        let codes = values
            .iter()
            .map(|value| self.code_of_string(value))
            .collect::<Option<Vec<_>>>()?;
        Some(
            codes
                .into_iter()
                .map(|code| GameValue::Code(Some(code)))
                .collect(),
        )
    }

    /// Evaluate the strings that a command runs as code
    pub(super) fn eval_code_arguments(&mut self, expression: &Expression) {
        for (argument, runs) in code_arguments(expression) {
            let code = match argument {
                Expression::String(..) => {
                    self.code_of_string(&GameValue::String(Some(argument.clone())))
                }
                Expression::UnaryCommand(UnaryCommand::Named(name), code, _)
                    if name.eq_ignore_ascii_case("toString")
                        && matches!(**code, Expression::Code(_)) =>
                {
                    Some((**code).clone())
                }
                _ => None,
            };
            let Some(code) = code else {
                continue;
            };
            let code = GameValue::Code(Some(code));
            match runs {
                Runs::Now => {
                    let magic = [("_x", GameValue::Config)];
                    let _ = self.cmd_generic_call(
                        &IndexSet::from([code]),
                        Some((&magic, &argument.span())),
                        true,
                    );
                }
                Runs::Once => {
                    let _ = self.cmd_generic_call(&IndexSet::from([code]), None, false);
                }
                Runs::Later(variables) => {
                    let variables: Vec<_> = variables
                        .iter()
                        .chain(&["_this"])
                        .map(|variable| (*variable, GameValue::Anything))
                        .collect();
                    self.external_new_scope(&[(code, argument.span())], &variables);
                }
                Runs::Elsewhere => {}
            }
        }
    }
    #[must_use]
    pub fn cmd_u_to_string(&mut self, rhs: &IndexSet<GameValue>) -> IndexSet<GameValue> {
        for possible in rhs {
            let GameValue::Code(Some(expression)) = possible else {
                continue;
            };
            let Expression::Code(statements) = expression else {
                continue;
            };
            // Not evaluated because it will often use a _x, but what it mentions is used
            self.code_used(expression);
            for mentioned in statements.walk_expressions() {
                if let Expression::Variable(var, span) = mentioned {
                    let _ = self.var_retrieve(var, span, true);
                }
            }
        }
        IndexSet::from([GameValue::String(None)])
    }
    #[must_use]
    pub fn cmd_b_select(
        &mut self,
        lhs: &IndexSet<GameValue>,
        rhs: &IndexSet<GameValue>,
        cmd_set: &IndexSet<GameValue>,
        source: &Range<usize>,
    ) -> IndexSet<GameValue> {
        let mut return_value = cmd_set.clone();
        // Check: `array select expression`
        let _ = self.cmd_generic_call(rhs, Some((&[("_x", GameValue::Anything)], source)), true);
        // if lhs is array, and rhs is bool/number then put array into return
        if lhs.len() == 1
            && rhs
                .iter()
                .any(|r| matches!(r, GameValue::Boolean(..)) || matches!(r, GameValue::Number(..)))
            && let Some(GameValue::Array(Some(gv_array), _)) = lhs.iter().next()
        {
            // return_value.clear(); // todo: could clear if we handle pushBack
            for gv_index in gv_array {
                for (element, _) in gv_index {
                    return_value.insert(element.clone());
                }
            }
        }
        return_value
    }

    /// `==` and `!=` can't compare arrays, code or hashmaps, or values of different types,
    /// the wiki can't express this so it is checked here
    pub fn cmd_eqx_type_check(
        &mut self,
        command: &str,
        source: &Range<usize>,
        lhs: (&Expression, &IndexSet<GameValue>),
        rhs: (&Expression, &IndexSet<GameValue>),
    ) {
        let mut reported = false;
        for (expression, set) in [lhs, rhs] {
            if !set.is_empty() && set.iter().all(GameValue::is_not_equatable) {
                reported = true;
                self.error_insert(Issue::InvalidArgs {
                    command: command.to_string(),
                    span: source.clone(),
                    variant: InvalidArgs::TypeNotExpected {
                        expected: GameValue::equatable(),
                        found: set.iter().cloned().collect(),
                        span: expression.span(),
                    },
                });
            }
        }
        if reported {
            return;
        }
        // Only when each side can be one type, a type mismatch is always an error
        let (Some(lhs_value), Some(rhs_value)) = (
            GameValue::single_equatable(lhs.1),
            GameValue::single_equatable(rhs.1),
        ) else {
            return;
        };
        if std::mem::discriminant(lhs_value) != std::mem::discriminant(rhs_value) {
            self.error_insert(Issue::InvalidArgs {
                command: command.to_string(),
                span: source.clone(),
                variant: InvalidArgs::TypeNotExpected {
                    expected: vec![lhs_value.make_generic()],
                    found: vec![rhs_value.clone()],
                    span: rhs.0.span(),
                },
            });
        }
    }

    pub fn cmd_eqx_count_lint(&mut self, lhs: &Expression, rhs: &Expression, equal_zero: bool) {
        let Expression::Number(float_ord::FloatOrd(0.0), _) = *rhs else {
            return;
        };
        let Expression::UnaryCommand(crate::UnaryCommand::Named(ref lhs_cmd), ref count_input, _) =
            *lhs
        else {
            return;
        };
        if lhs_cmd != "count" {
            return;
        }
        let count_input_set = self.eval_expression(count_input);
        if count_input_set.is_empty()
            || !count_input_set
                .iter()
                .all(|(arr, _)| matches!(arr, GameValue::Array(..)))
        {
            return;
        }
        self.error_insert(Issue::CountArrayComparison(
            equal_zero,
            lhs.span().start..rhs.span().end,
            count_input.source(false),
            count_input.span(),
        ));
    }
    /// emulate a possibly modified l-value array by a command
    pub fn cmd_generic_modify_lvalue(&mut self, lhs: &Expression) {
        let Expression::Variable(var_name, _) = lhs else {
            return;
        };
        // if var currently contains a specialized array, or a position whose height may now be another kind
        if !self
            .var_retrieve(var_name, &lhs.full_span(), true)
            .iter()
            .any(|(v, _)| {
                matches!(
                    v,
                    GameValue::Array(Some(_), _) | GameValue::Array(_, Some(_))
                )
            })
        {
            return;
        }
        // push a generic array
        self.var_assign(
            var_name,
            false,
            IndexSet::from([GameValue::Array(None, None)]),
            VarSource::Ignore,
        );
    }
    pub fn cmd_b_getvariable(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
    ) -> Option<IndexSet<GameValue>> {
        // matches `uiNamespace getVariable "var" and ["var", false]`
        fn get_source_var_lower(e: &Expression) -> Option<String> {
            match e {
                Expression::String(str, _, _) => Some(str.to_lowercase()),
                Expression::Array(arr, _) => arr.first().and_then(get_source_var_lower),
                _ => None,
            }
        }
        let source_var_lower = get_source_var_lower(rhs)?;
        if source_var_lower.contains("_fnc_") {
            // assume functions are compileFinaled
            return None;
        }
        let Expression::NularCommand(NularCommand { name: lhs_cmd }, _) = lhs else {
            return None;
        };
        let flag_type = match lhs_cmd.to_lowercase().as_str() {
            "uinamespace" => FlagType::FromUinamespace(lhs.clone(), source_var_lower),
            "profilenamespace" => FlagType::FromProfilenamespace(lhs.clone(), source_var_lower),
            _ => return None,
        };
        Some(IndexSet::from([
            GameValue::Anything,
            GameValue::Flag(flag_type),
        ]))
    }
}
