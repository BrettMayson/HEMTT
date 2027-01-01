use std::sync::Arc;

use hemtt_workspace::{
    path::LocateResult,
    position::Position,
    reporting::{Definition, FunctionDefinition, Output, Suppression, Symbol, Token},
};
use peekmore::{PeekMore, PeekMoreIterator};
use tracing::debug;

use crate::{
    Error,
    codes::{
        pe2_unexpected_eof::UnexpectedEOF, pe3_expected_ident::ExpectedIdent,
        pe4_unknown_directive::UnknownDirective, pe6_change_builtin::ChangeBuiltin,
        pe7_if_unit_or_function::IfUnitOrFunction, pe8_if_undefined::IfUndefined,
        pe12_include_not_found::IncludeNotFound, pe13_include_not_encased::IncludeNotEncased,
        pe14_include_unexpected_suffix::IncludeUnexpectedSuffix,
        pe15_if_invalid_operator::IfInvalidOperator,
        pe16_if_incompatible_types::IfIncompatibleType, pe19_pragma_unknown::PragmaUnknown,
        pe20_pragma_invalid_scope::PragmaInvalidScope,
        pe21_pragma_invalid_suppress::PragmaInvalidSuppress, pe23_if_has_include::IfHasInclude,
        pe26_unsupported_builtin::BuiltInNotSupported, pe27_unexpected_endif::UnexpectedEndif,
        pe28_unexpected_else::UnexpectedElse, pw1_redefine::RedefineMacro,
        pw4_include_case::IncludeCase, pw5_undef_not_defined::UndefNotDefined,
        pw6_include_forward_slash::IncludeForwardSlash,
    },
    defines::{DefineSource, Defines},
    ifstate::IfState,
    processor::pragma::{Flag, LINT_GROUPS},
};

use super::{
    Processor,
    pragma::{Pragma, Scope},
};

impl Processor {
    pub(crate) fn directive(
        &mut self,
        pragma: &mut Pragma,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
        buffer: &mut Vec<Output>,
    ) -> Result<bool, Error> {
        if let Some(token) = stream.peek()
            && token.symbol().is_directive()
        {
            stream.next();
            if let Some(command) = stream.peek()
                && command.symbol().is_word()
            {
                self.directive_command(pragma, stream, buffer)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn directive_command(
        &mut self,
        pragma: &mut Pragma,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
        buffer: &mut Vec<Output>,
    ) -> Result<(), Error> {
        let command = stream.next().expect("was peeked in directive()");
        self.directives.all.push(command.clone());
        let command_word = command.symbol().to_string();
        match (command_word.as_str(), self.ifstates.reading()) {
            ("include", true) => {
                self.directive_include(pragma, stream, buffer)?;
                Ok(())
            }
            ("define", true) => {
                self.directive_define(stream)?;
                Ok(())
            }
            ("undef", true) => {
                self.directive_undef(stream)?;
                Ok(())
            }
            ("if", true) => {
                self.directive_if(pragma, command.clone(), stream)?;
                self.open_conditional(command, stream, buffer);
                Ok(())
            }
            ("ifdef" | "ifndef", true) => {
                let outcome = command_word == "ifdef";
                self.directive_ifdef(pragma, command.clone(), outcome, stream)?;
                self.open_conditional(command, stream, buffer);
                Ok(())
            }
            ("if" | "ifdef" | "ifndef", false) => {
                self.ifstates.push(IfState::PassingChild(command));
                self.open_branches.push(None);
                self.skip_to_after_newline(stream, None);
                Ok(())
            }
            ("else", _) => {
                if self.ifstates.is_empty() {
                    return Err(UnexpectedElse::code(command.as_ref().clone()));
                }
                self.ifstates.flip(command.clone())?;
                Self::expect_nothing_to_newline(stream)?;
                self.flip_conditional(command, stream, buffer);
                Ok(())
            }
            ("endif", _) => {
                if self.ifstates.is_empty() {
                    return Err(UnexpectedEndif::code(command.as_ref().clone()));
                }
                self.ifstates.pop();
                self.close_conditional(&command, buffer);
                Self::expect_nothing_to_newline(stream)?;
                Ok(())
            }
            ("pragma", true) => {
                if self.next_word(stream, None)?.to_string() != "hemtt" {
                    self.skip_to_after_newline(stream, None);
                    return Ok(());
                }
                let command = self.next_word(stream, None)?;
                match command.to_string().as_str() {
                    "suppress" => {
                        let code = self.next_word(stream, None)?;
                        let lint = Self::read_lint(&code, stream)?;
                        let scope = self.read_scope(&command, pragma, stream)?;
                        if let Some(lint) = lint {
                            self.suppress_lint(&code, lint, scope, pragma);
                        } else {
                            pragma.suppress(&code, scope)?;
                        }
                    }
                    "flag" => {
                        let code = self.next_word(stream, None)?;
                        let scope = self.read_scope(&command, pragma, stream)?;
                        pragma.flag(&code, scope)?;
                    }
                    "ignore_variables" => self.read_ignored_variables(stream),
                    _ => return Err(PragmaUnknown::code(command.as_ref().clone())),
                }
                Ok(())
            }
            (_, false) => {
                self.skip_to_after_newline(stream, None);
                Ok(())
            }
            (_, true) => Err(UnknownDirective::code(command.as_ref().clone())),
        }
    }

    /// Reads the rest of a lint, like `sqf.unused`. `None` if the code isn't for a lint
    fn read_lint(
        group: &Arc<Token>,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
    ) -> Result<Option<Arc<Token>>, Error> {
        if !LINT_GROUPS.contains(&group.to_string().as_str()) {
            return Ok(None);
        }
        if stream.peek().is_none_or(|dot| dot.to_string() != ".") {
            return Err(PragmaInvalidSuppress::code(group.as_ref().clone()));
        }
        stream.next();
        Self::current_word(stream).map(Some)
    }

    /// The lint is not known here, what runs the lints checks it
    fn suppress_lint(
        &mut self,
        group: &Arc<Token>,
        lint: Arc<Token>,
        scope: Scope,
        pragma: &mut Pragma,
    ) {
        let position = lint.position();
        pragma.suppress_lint(self.directives.suppressions.len(), scope);
        self.directives.suppressions.push(Suppression {
            group: group.to_string(),
            lint: lint.to_string(),
            file: position.path().clone(),
            range: (position.end().offset(), None),
            token: lint,
        });
    }

    /// Reads the strings of `ignore_variables ["_a", "_b"]`
    fn read_ignored_variables(
        &mut self,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
    ) {
        let mut variable: Option<String> = None;
        for token in stream.by_ref() {
            let symbol = token.symbol();
            if symbol.is_newline() || symbol.is_eoi() {
                break;
            }
            if symbol.is_double_quote() {
                match variable.take() {
                    Some(variable) => self.directives.ignored_variables.push(variable),
                    None => variable = Some(String::new()),
                }
            } else if let Some(variable) = &mut variable {
                variable.push_str(&token.to_source());
            }
        }
    }

    pub(crate) fn read_scope(
        &mut self,
        command: &Arc<Token>,
        pragma: &Pragma,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
    ) -> Result<Scope, Error> {
        let mut hit_end = false;
        let scope_token = self.next_word(stream, None).unwrap_or_else(|_| {
            hit_end = true;
            Arc::new(Token::new(
                Symbol::Word("line".to_string()),
                command.position().clone(),
            ))
        });
        let Ok(scope) = scope_token.to_string().as_str().parse::<Scope>() else {
            return Err(PragmaInvalidScope::code(
                scope_token.as_ref().clone(),
                pragma.root,
            ));
        };
        if !hit_end {
            Self::expect_nothing_to_newline(stream)?;
        }
        Ok(scope)
    }

    #[allow(clippy::needless_pass_by_ref_mut)]
    pub(crate) fn directive_include(
        &mut self,
        pragma: &mut Pragma,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
        buffer: &mut Vec<Output>,
    ) -> Result<(), Error> {
        self.skip_whitespace(stream, None);
        let open = stream.next().expect("was peeked in directive()");
        if !open.symbol().is_include_enclosure() {
            let mut path = vec![open.clone()];
            while let Some(token) = stream.peek() {
                if token.symbol().is_newline() {
                    break;
                }
                path.push(stream.next().expect("was peeked in directive()"));
            }
            return Err(IncludeNotEncased::code(
                open.as_ref().clone(),
                path,
                if open.symbol().is_word() {
                    None
                } else {
                    Some(open.as_ref().clone())
                },
            ));
        }
        let close = open
            .symbol()
            .matching_enclosure()
            .expect("is_include_enclosure should always have a matching_enclosure");
        let mut path_tokens = Vec::new();
        for token in stream.by_ref() {
            let symbol = token.symbol();
            if symbol == &close {
                break;
            }
            if symbol.is_newline() {
                return Err(IncludeNotEncased::code(
                    token.as_ref().clone(),
                    path_tokens,
                    Some(open.as_ref().clone()),
                ));
            }
            if symbol.is_eoi() {
                return Err(UnexpectedEOF::code(token.as_ref().clone()));
            }
            path_tokens.push(token);
        }

        if let Err(Error::Code(code)) = Self::expect_nothing_to_newline(stream) {
            if let Some(token) = code.token() {
                return Err(IncludeUnexpectedSuffix::code(token.clone()));
            }
            return Err(Error::Code(code));
        }

        let current = self
            .file_stack
            .last()
            .expect("root file should always be present");
        let path = {
            let path = path_tokens
                .iter()
                .map(std::string::ToString::to_string)
                .collect::<String>();
            let Ok(Some(LocateResult {
                path: found_path,
                case_mismatch,
            })) = current.locate_with_pdrive(&path)
            else {
                if let Ok(possible) = current.parent().join(&path) {
                    self.add_include(possible, path_tokens.clone())?;
                }
                return Err(IncludeNotFound::code(path_tokens));
            };
            if let Some(case_mismatch) = case_mismatch {
                self.warnings.push(Arc::new(IncludeCase::new(
                    path_tokens.iter().map(|t| t.as_ref().clone()).collect(),
                    case_mismatch,
                )));
            }
            if path.contains('/')
                && let Some(slash) = path_tokens.iter().find(|t| t.to_source() == "/")
            {
                self.warnings
                    .push(Arc::new(IncludeForwardSlash::new(Box::new(
                        slash.as_ref().clone(),
                    ))));
            }
            found_path
        };
        let current_id = self.sources.file_id(current);
        let included_id = self.sources.file_id(&path);
        self.sources.clear_dependencies_of(included_id);
        self.sources.record_dependency(current_id, included_id);
        let tokens = crate::parse::file_with_sources(&path, &self.sources)?;
        for suppression in pragma.config_lints() {
            let suppression = Suppression {
                file: path.clone(),
                range: (0, None),
                ..self.directives.suppressions[suppression].clone()
            };
            self.directives.suppressions.push(suppression);
        }
        self.add_include(path, path_tokens)?;
        let mut stream = tokens.iter().cloned().peekmore();
        let ret = self.file(&mut pragma.child(), &mut stream, buffer);
        self.file_stack.pop();
        ret
    }

    pub(crate) fn directive_define(
        &mut self,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
    ) -> Result<(), Error> {
        let ident = self.next_word(stream, None)?;
        if !ident.symbol().is_word() {
            return Err(ExpectedIdent::code(ident.as_ref().clone()));
        }
        let ident_string = ident.symbol().to_string();
        let Some(next) = stream.peek() else {
            return Err(UnexpectedEOF::code(Token::new(
                Symbol::Eoi,
                ident.position().clone(),
            )));
        };
        if Defines::is_builtin(&ident_string) {
            return Err(ChangeBuiltin::code(ident.as_ref().clone()));
        }
        let redefined = match self.defines.remove(&ident_string) {
            Some((original, _, DefineSource::Source(file_stack))) => {
                Some(Some((Box::new(original.as_ref().clone()), file_stack)))
            }
            Some((_, _, DefineSource::CommandLine)) => Some(None),
            _ => None,
        };
        if let Some(original) = redefined {
            self.warnings.push(Arc::new(RedefineMacro::new(
                Box::new(ident.as_ref().clone()),
                self.file_stack.clone(),
                original,
            )));
        }
        let definition = match next.symbol() {
            Symbol::LeftParenthesis => Definition::Function({
                let args = Self::define_read_args(stream)?;
                let body = self.define_read_body(stream);
                let position = if body.is_empty() {
                    ident.position().clone()
                } else {
                    Position::new(
                        *body
                            .first()
                            .expect("must exist because of the if")
                            .position()
                            .start(),
                        *body
                            .last()
                            .expect("must exist because of the if")
                            .position()
                            .end(),
                        ident.position().path().clone(),
                    )
                };
                Arc::new(FunctionDefinition::new(position, args, body))
            }),
            Symbol::Newline | Symbol::Eoi => Definition::Unit,
            _ => Definition::Value(Arc::new(self.define_read_body(stream))),
        };
        #[cfg(feature = "lsp")]
        self.usage.insert(ident.position().clone(), Vec::new());
        self.macros
            .entry(ident_string.clone())
            .or_default()
            .push((ident.position().clone(), definition.clone()));
        self.defines.insert(
            &ident_string,
            (
                ident,
                definition,
                DefineSource::Source(self.file_stack.clone()),
            ),
        );
        Ok(())
    }

    pub(crate) fn directive_undef(
        &mut self,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
    ) -> Result<(), Error> {
        let ident = self.next_word(stream, None)?;
        if !ident.symbol().is_word() {
            return Err(ExpectedIdent::code(ident.as_ref().clone()));
        }
        let ident_string = ident.symbol().to_string();
        let rem = self.defines.remove(&ident_string);
        if rem.is_none() {
            self.warnings.push(Arc::new(UndefNotDefined::new(Box::new(
                ident.as_ref().clone(),
            ))));
        }
        Self::expect_nothing_to_newline(stream)
    }

    pub(crate) fn directive_if(
        &mut self,
        pragma: &Pragma,
        command: Arc<Token>,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
    ) -> Result<(), Error> {
        fn read_value(
            stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
        ) -> Vec<Arc<Token>> {
            let mut tokens = Vec::new();
            while stream.peek().is_some() {
                let token = stream
                    .peek()
                    .expect("peeked in the if statement, so there should be a token")
                    .clone();
                if token.symbol().is_whitespace() || token.symbol().is_newline() {
                    break;
                }
                tokens.push(token);
                stream.next();
            }
            tokens
        }
        #[allow(clippy::type_complexity)]
        fn resolve_value(
            defines: &mut Defines,
            token: Arc<Token>,
        ) -> Result<(Arc<Vec<Arc<Token>>>, bool), Error> {
            if let Some((_, definition, _)) = defines.get_with_gen(&token, Some(token.position())) {
                if let Definition::Value(tokens) = definition {
                    return Ok((tokens, true));
                }
                return Err(IfUnitOrFunction::code(
                    token.as_ref().clone(),
                    &defines.clone(),
                ));
            }
            Ok((Arc::new(vec![token]), false))
        }
        self.skip_whitespace(stream, None);
        let left = read_value(stream);
        if !left.is_empty()
            && &Symbol::Word(String::from("__has_include"))
                == left
                    .first()
                    .expect("left is not empty, must exist")
                    .symbol()
        {
            if pragma.is_flagged(&Flag::Pe23IgnoreIfHasInclude) {
                debug!(
                    "ignoring __has_include due to pragma flag, this config will not be rapified"
                );
                self.directives.no_rapify = true;
                self.ifstates.push_if(command, false);
                self.skip_to_after_newline(stream, None);
                return Ok(());
            }
            return Err(IfHasInclude::code(
                left.first()
                    .expect("left is not empty, must exist")
                    .as_ref()
                    .clone(),
            ));
        }
        if let Some(token) = unsupported_builtin(&left) {
            return self.if_unsupported_builtin(pragma, command, &token, stream);
        }
        let (left, left_defined) = if left.len() == 1 {
            resolve_value(
                &mut self.defines,
                left.into_iter()
                    .next()
                    .expect("length is 1, next will exist"),
            )?
        } else {
            (Arc::new(left), false)
        };
        if left.is_empty() {
            return Err(UnexpectedEOF::code(command.as_ref().clone()));
        }
        self.skip_whitespace(stream, None);
        #[allow(unused_assignments)]
        let mut operators = Vec::new();
        let (right, right_defined) = if stream.peek().map(|t| t.symbol()) == Some(&Symbol::Newline)
        {
            let pos = stream
                .peek()
                .expect("peeked in the if statement, so there should be a token")
                .position()
                .clone();
            if !left_defined {
                return Err(IfUndefined::code(left[0].as_ref().clone(), &self.defines));
            }
            let equals = Arc::new(Token::new(Symbol::Equals, pos.clone()));
            operators = vec![equals.clone(), equals];
            (
                Arc::new(vec![Arc::new(Token::new(Symbol::Digit(1), pos))]),
                false,
            )
        } else {
            operators = read_value(stream);
            self.skip_whitespace(stream, None);
            let right = read_value(stream);
            if let Some(token) = unsupported_builtin(&right) {
                return self.if_unsupported_builtin(pragma, command, &token, stream);
            }
            if right.is_empty() {
                return Err(UnexpectedEOF::code(
                    operators
                        .last()
                        .expect("right should exists at this point")
                        .as_ref()
                        .clone(),
                ));
            }
            if right.len() == 1 {
                resolve_value(
                    &mut self.defines,
                    right
                        .into_iter()
                        .next()
                        .expect("length is 1, next will exist"),
                )?
            } else {
                (Arc::new(right), false)
            }
        };
        let operator = operators
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<String>();
        let left_string = left
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<String>();
        let right_string = right
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<String>();
        let read = match operator.as_str() {
            "==" => left_string == right_string,
            "!=" => left_string != right_string,
            ">" | ">=" | "<" | "<=" => {
                let Ok(left_f64) = left_string.parse::<f64>() else {
                    return Err(IfIncompatibleType::code(
                        &(left, left_defined),
                        operators,
                        &(right, right_defined),
                    ));
                };
                let Ok(right_f64) = right_string.parse::<f64>() else {
                    return Err(IfIncompatibleType::code(
                        &(left, left_defined),
                        operators,
                        &(right, right_defined),
                    ));
                };
                match operator.as_str() {
                    ">" => left_f64 > right_f64,
                    ">=" => left_f64 >= right_f64,
                    "<" => left_f64 < right_f64,
                    "<=" => left_f64 <= right_f64,
                    _ => unreachable!(),
                }
            }
            _ => {
                return Err(IfInvalidOperator::code(
                    operators.iter().map(|t| t.as_ref().clone()).collect(),
                ));
            }
        };
        self.ifstates.push_if(command, read);
        Self::expect_nothing_to_newline(stream)?;
        Ok(())
    }

    pub(crate) fn directive_ifdef(
        &mut self,
        pragma: &Pragma,
        command: Arc<Token>,
        outcome: bool,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
    ) -> Result<(), Error> {
        let ident = self.next_word(stream, None)?;
        if !ident.symbol().is_word() {
            return Err(ExpectedIdent::code(ident.as_ref().clone()));
        }
        if let Some(token) = unsupported_builtin(std::slice::from_ref(&ident)) {
            return self.if_unsupported_builtin(pragma, command, &token, stream);
        }
        let ident_string = ident.symbol().to_string();
        self.ifstates
            .push_if(command, self.defines.contains_key(&ident_string) == outcome);
        Self::expect_nothing_to_newline(stream)
    }

    /// A built-in macro HEMTT does not support was used in an `#if`, `#ifdef` or `#ifndef`
    ///
    /// Without `pe26_ignore_unsupported_builtin` this is an error, as HEMTT would
    /// otherwise silently pick a branch at build time that the game would evaluate differently.
    /// With the flag, the condition is treated as false and the file is not rapified,
    /// so the game evaluates the condition itself.
    fn if_unsupported_builtin(
        &mut self,
        pragma: &Pragma,
        command: Arc<Token>,
        token: &Token,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
    ) -> Result<(), Error> {
        if !pragma.is_flagged(&Flag::Pe26IgnoreUnsupportedBuiltin) {
            return Err(BuiltInNotSupported::code_in_directive(token.clone()));
        }
        debug!(
            "ignoring unsupported built-in `{}` due to pragma flag, this file will not be rapified",
            token.symbol()
        );
        self.directives.no_rapify = true;
        self.ifstates.push_if(command, false);
        self.skip_to_after_newline(stream, None);
        Ok(())
    }
}

/// The first built-in macro HEMTT does not support in `tokens`
fn unsupported_builtin(tokens: &[Arc<Token>]) -> Option<Arc<Token>> {
    tokens
        .iter()
        .find(|t| matches!(t.symbol(), Symbol::Word(w) if Defines::is_unsupported_builtin(w)))
        .cloned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use hemtt_workspace::reporting::{Definition, Symbol};

    use crate::processor::{Processor, pragma::Pragma, tests};

    #[test]
    fn directive_define_unit() {
        let mut stream = tests::setup("#define FLAG");
        let mut processor = Processor::default();
        processor
            .directive(&mut Pragma::root(), &mut stream, &mut Vec::new())
            .unwrap();
        assert_eq!(processor.defines.global().len(), 1);
        assert_eq!(
            processor.defines.get_test("FLAG").unwrap().1,
            Definition::Unit
        );
    }

    #[test]
    fn directive_define_value() {
        let mut stream = tests::setup("#define FLAG 1");
        let mut processor = Processor::default();
        processor
            .directive(&mut Pragma::root(), &mut stream, &mut Vec::new())
            .unwrap();
        assert_eq!(processor.defines.global().len(), 1);
        assert_eq!(
            processor
                .defines
                .get_test("FLAG")
                .unwrap()
                .1
                .as_value()
                .unwrap()[0]
                .symbol(),
            &Symbol::Digit(1)
        );
    }
}
