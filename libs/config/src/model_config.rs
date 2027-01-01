//! The `model.cfg` files used for a model

use std::collections::{HashMap, HashSet};

use hemtt_common::config::PreprocessorOptions;
use hemtt_preprocessor::Processor;
use hemtt_workspace::WorkspacePath;

use crate::{Config, resolved::Resolved};

/// The layer of the file being checked, see [`Resolved::add`]
pub const OWN: usize = usize::MAX;

/// Everything from the `model.cfg` files in the parent folders of a folder, and in the folder itself
///
/// `options` are the ones of the project, the files are checked with them too.
/// `own` is used for the one in the folder itself if it was already parsed.
/// `None` if one of them can't be read, as nothing can be said for sure without it, or if there are none.
pub fn load(
    folder: &WorkspacePath,
    own: Option<&Config>,
    options: &PreprocessorOptions,
) -> Option<Resolved> {
    let mut folders = vec![folder.clone()];
    loop {
        let current = folders.last().expect("has at least the first folder");
        let parent = current.parent();
        if parent.as_str() == current.as_str() || parent.as_str().is_empty() {
            break;
        }
        folders.push(parent);
    }
    let mut resolved = None;
    for (layer, current) in folders.iter().rev().enumerate() {
        if current.as_str() == folder.as_str()
            && let Some(own) = own
        {
            resolved.get_or_insert_with(Resolved::default).add(own, OWN);
            continue;
        }
        let Some(path) = current
            .read_dir()
            .ok()?
            .into_iter()
            .find(crate::files::is_model_config)
        else {
            continue;
        };
        let processed = Processor::run(&path, options).ok()?;
        let (config, errors) = crate::parse::parse(&processed);
        if !errors.is_empty() {
            return None;
        }
        resolved
            .get_or_insert_with(Resolved::default)
            .add(&config?, layer);
    }
    resolved
}

/// The bones of a skeleton, with the ones it inherits
pub struct Bones {
    /// The names in lowercase, with the name of their parent
    pub bones: HashMap<String, String>,
}

impl Bones {
    /// `None` if the bones are not all known
    pub fn of(skeletons: &Resolved, name: &str) -> Option<Self> {
        let mut bones = HashMap::new();
        let mut seen = HashSet::new();
        let mut next = name.to_ascii_lowercase();
        while !next.is_empty() {
            if !seen.insert(next.clone()) {
                return None;
            }
            let skeleton = skeletons.class(&next)?;
            if skeleton.unknown {
                return None;
            }
            if skeleton.value("skeletonBones").is_some() {
                let (pairs, _) = skeleton.strings("skeletonBones")?;
                for pair in pairs.chunks(2) {
                    bones
                        .entry(pair[0].value().to_ascii_lowercase())
                        .or_insert_with(|| {
                            pair.get(1)
                                .map_or_else(String::new, |p| p.value().to_ascii_lowercase())
                        });
                }
            }
            next = match skeleton.value("skeletonInherit") {
                Some(_) => skeleton
                    .string("skeletonInherit")?
                    .0
                    .value()
                    .to_ascii_lowercase(),
                None => String::new(),
            };
        }
        Some(Self { bones })
    }

    pub fn contains(&self, name: &str) -> bool {
        self.bones.contains_key(&name.to_ascii_lowercase())
    }
}
