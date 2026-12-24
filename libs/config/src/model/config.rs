use hemtt_common::version::Version;

use crate::{Class, Number, Property, Value, analyze::CfgPatch, model::property::PropertyVecExt};

#[derive(Clone, Debug, PartialEq)]
/// A config file
pub struct Config(pub Vec<Property>);

impl Config {
    #[must_use]
    pub fn to_class(&self) -> Class {
        Class::Root {
            properties: self.0.clone(),
        }
    }

    #[must_use]
    /// Get the patches
    pub fn get_patches(&self) -> Vec<CfgPatch> {
        let mut patches = Vec::new();
        for property in &self.0 {
            if let Property::Class(Class::Local {
                name, properties, ..
            }) = property
                && name.as_str().eq_ignore_ascii_case("cfgpatches")
            {
                for patch in properties {
                    if let Property::Class(Class::Local {
                        name, properties, ..
                    }) = patch
                    {
                        let mut required_version = Version::new(0, 0, 0, None);
                        for property in properties {
                            if let Property::Entry { name, value, .. } = property
                                && name.as_str().eq_ignore_ascii_case("requiredversion")
                                && let Value::Number(Number::Float32 { value, .. }) = value
                            {
                                required_version = Version::from(*value);
                            }
                        }
                        patches.push(CfgPatch::new(name.clone(), required_version));
                    }
                }
            }
        }
        patches
    }

    #[must_use]
    /// The functions in `CfgFunctions` that the game runs by itself, like with `preInit = 1`
    ///
    /// The names are in lowercase
    pub fn functions_run_by_game(&self) -> Vec<String> {
        fn classes(properties: &[Property]) -> impl Iterator<Item = (&str, &[Property])> {
            properties.iter().filter_map(|property| match property {
                Property::Class(Class::Local {
                    name, properties, ..
                }) => Some((name.as_str(), properties.as_slice())),
                _ => None,
            })
        }
        let mut found = Vec::new();
        for (_, tags) in
            classes(&self.0).filter(|(name, _)| name.eq_ignore_ascii_case("CfgFunctions"))
        {
            for (tag_class, categories) in classes(tags) {
                let tag = categories
                    .iter()
                    .find_map(|property| match property {
                        Property::Entry {
                            name,
                            value: Value::Str(tag),
                            ..
                        } if name.as_str().eq_ignore_ascii_case("tag") => Some(tag.value()),
                        _ => None,
                    })
                    .unwrap_or(tag_class);
                for (function, properties) in
                    classes(categories).flat_map(|(_, functions)| classes(functions))
                {
                    let runs = properties.iter().any(|property| {
                        matches!(property, Property::Entry { name, .. }
                            if ["preinit", "postinit", "prestart"]
                                .contains(&name.as_str().to_ascii_lowercase().as_str()))
                    });
                    if runs {
                        found.push(format!("{tag}_fnc_{function}").to_lowercase());
                    }
                }
            }
        }
        found
    }

    pub fn auto_units(&mut self, prefixes: &[&str]) -> usize {
        self.auto_add("CfgVehicles", "units", prefixes)
    }

    pub fn auto_weapons(&mut self, prefixes: &[&str]) -> usize {
        self.auto_add("CfgWeapons", "weapons", prefixes)
    }

    fn auto_add(&mut self, source_cfg: &str, target: &str, prefixes: &[&str]) -> usize {
        let mut classes_to_add = Vec::new();
        let Some(Property::Class(Class::Local {
            properties: cfg_vehicles,
            ..
        })) = self.0.child(source_cfg)
        else {
            tracing::debug!("{} not found", source_cfg);
            return 0;
        };
        let prefixes = prefixes
            .iter()
            .map(|s| s.to_lowercase())
            .collect::<Vec<_>>();
        for vehicle in cfg_vehicles {
            if let Property::Class(Class::Local { name, .. }) = vehicle
                && prefixes
                    .iter()
                    .any(|prefix| name.as_str().to_lowercase().starts_with(prefix))
            {
                classes_to_add.push(name.clone());
            }
        }
        let Some(Property::Class(Class::Local {
            properties: cfg_patches,
            ..
        })) = self.0.child_mut("CfgPatches")
        else {
            tracing::debug!("CfgPatches not found");
            return 0;
        };
        if cfg_patches.len() != 1 {
            tracing::debug!("Expected exactly one CfgPatch, found {}", cfg_patches.len());
            return 0;
        }
        let Some(Property::Class(Class::Local {
            properties: cfg_patch,
            ..
        })) = cfg_patches.first_mut()
        else {
            return 0;
        };
        let Some(Property::Entry { value, .. }) = cfg_patch.child_mut(target) else {
            tracing::debug!("{} not found in CfgPatches", target);
            return 0;
        };
        let Value::Array(arr) = value else {
            tracing::debug!("{} in CfgPatches is not an array", target);
            return 0;
        };
        // Arma compares class names case-insensitively, a class listed by hand is not added again
        let mut listed = arr
            .items
            .iter()
            .filter_map(|item| match item {
                super::Item::Str(s) => Some(s.value().to_lowercase()),
                _ => None,
            })
            .collect::<std::collections::HashSet<_>>();
        let mut added = 0;
        for class in classes_to_add {
            if listed.insert(class.as_str().to_lowercase()) {
                arr.items.push(super::Item::Str(class.to_str()));
                added += 1;
            }
        }
        added
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for Config {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.to_class().serialize(serializer)
    }
}
