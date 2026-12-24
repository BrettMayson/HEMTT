//! What the game passes to the code of event handlers

use std::ops::Range;

use arma3_wiki::model::{EventHandlerNamespace, ParsedEventHandler};
use indexmap::IndexSet;

use super::{
    Inspector,
    game_value::{GameValue, NilSource},
};
use crate::{Expression, parser::database::Database};

/// The events with a name, in any case, that can be added by one of the namespaces
pub fn find_events<'a>(
    database: &'a Database,
    namespaces: &[EventHandlerNamespace],
    name: &str,
) -> Vec<(EventHandlerNamespace, &'a ParsedEventHandler)> {
    namespaces
        .iter()
        .filter_map(|namespace| {
            database
                .wiki()
                .event_handlers()
                .get(namespace)?
                .iter()
                .find(|event| event.id().eq_ignore_ascii_case(name))
                .map(|event| (*namespace, event))
        })
        .collect()
}

#[must_use]
/// If `_this` is an array with the documented parameters
///
/// `HitPart` gets an array of hits instead, each with the parameters. The wiki data can't express
/// that, but the example shows it. Events without parameters may only be undocumented.
pub fn has_known_parameters(event: &ParsedEventHandler) -> bool {
    !event.params().is_empty()
        && !event
            .examples()
            .iter()
            .any(|example| example.contains("forEach _this"))
}

/// If events of this namespace can be added to one of the targets
fn can_target(namespace: EventHandlerNamespace, target: &IndexSet<GameValue>) -> bool {
    target.is_empty()
        || target.iter().any(|value| match value {
            GameValue::Object => matches!(
                namespace,
                EventHandlerNamespace::Standard | EventHandlerNamespace::Projectile
            ),
            GameValue::Group => namespace == EventHandlerNamespace::Group,
            GameValue::Control | GameValue::Display => {
                namespace == EventHandlerNamespace::UserInterface
            }
            GameValue::Namespace => namespace == EventHandlerNamespace::Mission,
            _ => true,
        })
}

impl Inspector<'_> {
    /// Evaluate the code of an event handler, with `_this` as the event passes it
    ///
    /// `arguments` are the arguments of the command or function that adds it, with the event and
    /// the code at the given indexes
    pub(super) fn event_handler(
        &mut self,
        namespaces: &[EventHandlerNamespace],
        target: Option<&IndexSet<GameValue>>,
        arguments: &[Vec<(GameValue, Range<usize>)>],
        (event, code): (usize, usize),
        vars: &[(&str, GameValue)],
    ) {
        let Some(code) = arguments.get(code) else {
            return;
        };
        let this = match arguments.get(event).map(Vec::as_slice) {
            Some([(GameValue::String(Some(Expression::String(name, span, _))), _)]) => {
                let namespaces: Vec<_> = namespaces
                    .iter()
                    .copied()
                    .filter(|namespace| target.is_none_or(|target| can_target(*namespace, target)))
                    .collect();
                self.event_arguments(&namespaces, name, span)
            }
            _ => GameValue::Anything,
        };
        let mut vars = vars.to_vec();
        vars.push(("_this", this));
        let code: Vec<_> = code
            .iter()
            .map(|(value, span)| {
                let parsed = self
                    .code_of_string(value)
                    .map(|code| GameValue::Code(Some(code)));
                (parsed.unwrap_or_else(|| value.clone()), span.clone())
            })
            .collect();
        self.external_new_scope(&code, &vars);
    }

    /// The array in `_this`, with the type of every parameter
    fn event_arguments(
        &self,
        namespaces: &[EventHandlerNamespace],
        name: &str,
        span: &Range<usize>,
    ) -> GameValue {
        let events = find_events(self.database, namespaces, name);
        if events.is_empty() || !events.iter().all(|(_, event)| has_known_parameters(event)) {
            return GameValue::Anything;
        }
        // it could be any of the events with this name
        let count = events
            .iter()
            .map(|(_, event)| event.params().len())
            .max()
            .unwrap_or_default();
        let parameters = (0..count)
            .map(|index| {
                let types: IndexSet<GameValue> = events
                    .iter()
                    .flat_map(|(_, event)| {
                        event.params().get(index).map_or_else(
                            || IndexSet::from([GameValue::Anything]),
                            |param| GameValue::from_wiki_value(param.typ(), NilSource::Generic),
                        )
                    })
                    .collect();
                types.into_iter().map(|typ| (typ, span.clone())).collect()
            })
            .collect();
        GameValue::Array(Some(parameters), None)
    }

    /// The types of `_this select index`, if they are known
    pub(super) fn select_from_this(
        &mut self,
        array: &Expression,
        index: &Expression,
    ) -> Option<IndexSet<GameValue>> {
        let (Expression::Variable(name, _), Expression::Number(index, _)) = (array, index) else {
            return None;
        };
        if !name.eq_ignore_ascii_case("_this") {
            return None;
        }
        self.this_elements()?
            .into_iter()
            .enumerate()
            .find(|(position, _)| position.to_string() == index.0.to_string())
            .map(|(_, types)| types)
    }

    /// The types of the elements of `_this`, if they are known
    ///
    /// Only what is passed to an event handler is tracked
    pub(super) fn this_elements(&mut self) -> Option<Vec<IndexSet<GameValue>>> {
        let this = self.var_retrieve("_this", &(0..0), true);
        match this.into_iter().collect::<Vec<_>>().as_slice() {
            [(GameValue::Array(Some(elements), _), _)] => Some(
                elements
                    .iter()
                    .map(|element| element.iter().map(|(value, _)| value.clone()).collect())
                    .collect(),
            ),
            _ => None,
        }
    }
}
