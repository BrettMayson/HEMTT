use serde::{Deserialize, Serialize};

use crate::{Key, Totals};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Package {
    #[serde(rename = "@name")]
    name: String,
    #[serde(rename = "Key")]
    #[serde(default)]
    keys: Vec<Key>,
    #[serde(rename = "Container")]
    #[serde(default)]
    containers: Vec<Self>,
}

impl Package {
    #[must_use]
    pub const fn new(name: String) -> Self {
        Self {
            name,
            keys: Vec::new(),
            containers: Vec::new(),
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn keys(&self) -> &[Key] {
        &self.keys
    }

    pub const fn keys_mut(&mut self) -> &mut Vec<Key> {
        &mut self.keys
    }

    pub fn add_key(&mut self, key: Key) {
        self.keys.push(key);
    }

    pub fn extend_keys<I: IntoIterator<Item = Key>>(&mut self, iter: I) {
        self.keys.extend(iter);
    }

    #[must_use]
    pub fn containers(&self) -> &[Self] {
        &self.containers
    }

    pub fn sort(&mut self) {
        self.keys.sort_by(|a, b| a.id().cmp(b.id()));
        self.containers.sort_by(|a, b| a.name().cmp(b.name()));
        for container in &mut self.containers {
            container.sort();
        }
    }

    #[must_use]
    pub fn totals(&self) -> Totals {
        let mut totals = Totals::default();
        for key in &self.keys {
            // An empty tag is not a translation, unless the key allows it to be empty
            let translated =
                |value: Option<&str>| value.is_some_and(|v| !v.is_empty() || key.allow_empty());
            totals.inc();
            if translated(key.original()) {
                totals.inc_original();
            }
            if translated(key.english()) {
                totals.inc_english();
            }
            if translated(key.czech()) {
                totals.inc_czech();
            }
            if translated(key.french()) {
                totals.inc_french();
            }
            if translated(key.spanish()) {
                totals.inc_spanish();
            }
            if translated(key.italian()) {
                totals.inc_italian();
            }
            if translated(key.polish()) {
                totals.inc_polish();
            }
            if translated(key.portuguese()) {
                totals.inc_portuguese();
            }
            if translated(key.russian()) {
                totals.inc_russian();
            }
            if translated(key.german()) {
                totals.inc_german();
            }
            if translated(key.korean()) {
                totals.inc_korean();
            }
            if translated(key.japanese()) {
                totals.inc_japanese();
            }
            if translated(key.chinese()) {
                totals.inc_chinese();
            }
            if translated(key.chinesesimp()) {
                totals.inc_chinesesimp();
            }
            if translated(key.turkish()) {
                totals.inc_turkish();
            }
            if translated(key.swedish()) {
                totals.inc_swedish();
            }
            if translated(key.slovak()) {
                totals.inc_slovak();
            }
            if translated(key.serbocroatian()) {
                totals.inc_serbocroatian();
            }
            if translated(key.norwegian()) {
                totals.inc_norwegian();
            }
            if translated(key.icelandic()) {
                totals.inc_icelandic();
            }
            if translated(key.hungarian()) {
                totals.inc_hungarian();
            }
            if translated(key.greek()) {
                totals.inc_greek();
            }
            if translated(key.finnish()) {
                totals.inc_finnish();
            }
            if translated(key.dutch()) {
                totals.inc_dutch();
            }
            if translated(key.ukrainian()) {
                totals.inc_ukrainian();
            }
            if translated(key.danish()) {
                totals.inc_danish();
            }
            if translated(key.bulgarian()) {
                totals.inc_bulgarian();
            }
            if translated(key.latin()) {
                totals.inc_latin();
            }
        }
        for container in &self.containers {
            totals.merge(&container.totals());
        }
        totals
    }
}
