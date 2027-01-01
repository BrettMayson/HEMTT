//! Config classes with their inheritance applied

use std::{collections::HashMap, rc::Rc};

use crate::{Class, Config, Item, Property, Str, Value};

#[derive(Debug, Clone, Default)]
/// A class with everything it inherits
pub struct Resolved {
    /// Some of the class is not known, because it, or a class it inherits from, is external
    pub unknown: bool,
    entries: HashMap<String, Entry>,
    classes: HashMap<String, Rc<Self>>,
}

#[derive(Debug, Clone)]
struct Entry {
    value: Rc<Value>,
    /// How many configs were added before the one it is from
    layer: usize,
}

impl Resolved {
    /// Add a config on top of this one, the same way the game loads an addon after another
    ///
    /// `layer` tells apart the configs, as the spans of a config only make sense in its own file.
    pub fn add(&mut self, config: &Config, layer: usize) {
        self.add_properties(&config.0, &[], layer);
    }

    fn add_properties(&mut self, properties: &[Property], outer: &[&Self], layer: usize) {
        // What a child can inherit from is found in the classes around it, so they are copied here
        for property in properties {
            match property {
                Property::Entry { name, value, .. } => {
                    self.entries.insert(
                        name.as_str().to_ascii_lowercase(),
                        Entry {
                            value: Rc::new(value.clone()),
                            layer,
                        },
                    );
                }
                Property::Class(Class::External { name }) => {
                    self.classes
                        .entry(name.as_str().to_ascii_lowercase())
                        .or_insert_with(|| Rc::new(Self::external()));
                }
                Property::Class(Class::Local {
                    name,
                    parent,
                    properties,
                    ..
                }) => {
                    let name = name.as_str().to_ascii_lowercase();
                    let existing = self.classes.get(&name);
                    let mut class = match parent {
                        // `class A: A` inherits from the `A` of an outer class
                        Some(parent) if parent.as_str().eq_ignore_ascii_case(&name) => outer
                            .iter()
                            .rev()
                            .find_map(|class| class.classes.get(&name))
                            .or(existing)
                            .map_or_else(Self::external, |class| (**class).clone()),
                        Some(parent) => {
                            let parent = parent.as_str().to_ascii_lowercase();
                            self.classes
                                .get(&parent)
                                .or_else(|| {
                                    outer
                                        .iter()
                                        .rev()
                                        .find_map(|class| class.classes.get(&parent))
                                })
                                .map_or_else(Self::external, |class| (**class).clone())
                        }
                        None => existing.map_or_else(Self::default, |class| (**class).clone()),
                    };
                    let mut around = outer.to_vec();
                    around.push(self);
                    class.add_properties(properties, &around, layer);
                    self.classes.insert(name, Rc::new(class));
                }
                Property::Delete(name) => {
                    self.classes.remove(&name.as_str().to_ascii_lowercase());
                }
                Property::Class(Class::Root { .. })
                | Property::MissingSemicolon(..)
                | Property::ExtraSemicolon(..) => {}
            }
        }
    }

    fn external() -> Self {
        Self {
            unknown: true,
            ..Self::default()
        }
    }

    #[must_use]
    /// Get a class by its name, in any case
    pub fn class(&self, name: &str) -> Option<&Self> {
        self.classes.get(&name.to_ascii_lowercase()).map(Rc::as_ref)
    }

    /// The names, in lowercase, and the classes
    pub fn classes(&self) -> impl Iterator<Item = (&str, &Self)> {
        self.classes
            .iter()
            .map(|(name, class)| (name.as_str(), class.as_ref()))
    }

    #[must_use]
    /// Get the value of a property, and the layer it is from
    pub fn value(&self, name: &str) -> Option<(&Value, usize)> {
        self.entries
            .get(&name.to_ascii_lowercase())
            .map(|entry| (entry.value.as_ref(), entry.layer))
    }

    #[must_use]
    /// Get the value of a property that is a string, and the layer it is from
    pub fn string(&self, name: &str) -> Option<(&Str, usize)> {
        match self.value(name)? {
            (Value::Str(value), layer) => Some((value, layer)),
            _ => None,
        }
    }

    #[must_use]
    /// Get the strings in a property that is an array, and the layer it is from
    ///
    /// `None` if it isn't an array, if anything in it isn't a string, or if it uses `+=`
    /// as what it is added to is not known
    pub fn strings(&self, name: &str) -> Option<(Vec<&Str>, usize)> {
        let (Value::Array(array), layer) = self.value(name)? else {
            return None;
        };
        if array.expand() {
            return None;
        }
        array
            .items()
            .iter()
            .map(|item| match item {
                Item::Str(value) => Some(value),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .map(|values| (values, layer))
    }
}
