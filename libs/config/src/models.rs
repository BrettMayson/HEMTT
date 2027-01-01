//! The models used by a config

use std::{
    collections::{HashMap, HashSet},
    io::BufReader,
    sync::{Arc, LazyLock, Mutex},
};

use hemtt_common::similar_values;
use hemtt_p3d::{LOD, P3D};
use hemtt_workspace::{WorkspacePath, reporting::Processed};

use crate::{Class, Config, Property, Str, resolved::Resolved};

const GEOMETRY: f32 = 1e13;
const MEMORY: f32 = 1e15;

#[derive(Debug)]
/// What the lints need to know about a model, names are in lowercase
pub struct ModelInfo {
    /// Nothing to see in any LOD, used on purpose to hide something
    pub empty: bool,
    /// Named selections in any LOD
    pub selections: HashSet<String>,
    /// Named selections in the Memory LOD, `None` without one
    pub memory: Option<HashSet<String>>,
    /// Total mass in the Geometry LOD, `None` without one or if it is empty
    pub mass: Option<f32>,
}

impl ModelInfo {
    fn new(p3d: &P3D) -> Self {
        let mut selections = HashSet::new();
        for lod in &p3d.lods {
            selections.extend(named_selections(lod));
        }
        #[expect(
            clippy::float_cmp,
            reason = "The resolution of a LOD is used as an identifier"
        )]
        let lod = |resolution: f32| p3d.lods.iter().find(|lod| lod.resolution == resolution);
        Self {
            empty: p3d.lods.iter().all(|lod| lod.faces.is_empty()),
            selections,
            memory: lod(MEMORY).map(|lod| named_selections(lod).collect()),
            mass: lod(GEOMETRY).filter(|lod| !lod.points.is_empty()).map(mass),
        }
    }
}

fn named_selections(lod: &LOD) -> impl Iterator<Item = String> {
    lod.taggs
        .iter()
        .filter(|(name, _)| !name.starts_with('#'))
        .map(|(name, _)| name.to_ascii_lowercase())
}

fn mass(lod: &LOD) -> f32 {
    lod.taggs
        .iter()
        .filter(|(name, _)| name == "#Mass#")
        .flat_map(|(_, data)| data.as_chunks::<4>().0)
        .map(|bytes| f32::from_le_bytes(*bytes))
        .sum()
}

/// When a file was modified, and its size
type Version = (Option<std::time::SystemTime>, u64);
type Cache = Mutex<HashMap<WorkspacePath, (Version, Option<Arc<ModelInfo>>)>>;

/// Find a model in the project, `None` if it isn't in the project, or is already binarized
pub fn find(path: &str, processed: &Processed) -> Option<(WorkspacePath, Arc<ModelInfo>)> {
    // Models are used by many classes, and the editor checks a file again after every change
    static CACHE: LazyLock<Cache> = LazyLock::new(Cache::default);

    let workspace = processed.sources().first().map(|(path, _)| path)?;
    let mut path = format!("\\{}", path.trim_start_matches('\\'));
    if !path.to_ascii_lowercase().ends_with(".p3d") {
        path.push_str(".p3d");
    }
    let path = workspace.locate(&path).ok()??.path;
    let metadata = path.metadata().ok()?;
    let version = (metadata.modified, metadata.len);
    if let Some((cached, info)) = CACHE.lock().ok()?.get(&path)
        && *cached == version
    {
        return info.clone().map(|info| (path, info));
    }
    let info = path
        .open_file()
        .ok()
        .and_then(|file| P3D::read(&mut BufReader::new(file)).ok())
        .map(|p3d| Arc::new(ModelInfo::new(&p3d)));
    CACHE
        .lock()
        .ok()?
        .insert(path.clone(), (version, info.clone()));
    info.map(|info| (path, info))
}

/// Does the folder have a config that binarize uses in place of `model.cfg`?
///
/// It can be named after the model or after the folder.
pub fn has_other_config(folder: &WorkspacePath, model: &str) -> bool {
    let names = [format!("{model}.cfg"), format!("{}.cfg", folder.filename())];
    folder.read_dir().is_ok_and(|entries| {
        entries.iter().any(|entry| {
            let filename = entry.filename();
            !crate::files::is_model_config(entry)
                && names.iter().any(|name| filename.eq_ignore_ascii_case(name))
        })
    })
}

/// Names that are close to one that doesn't exist
pub fn similar(name: &str, names: &HashSet<String>) -> Vec<String> {
    let mut names: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| !name.starts_with("proxy:"))
        .collect();
    names.sort_unstable();
    similar_values(name, &names)
        .into_iter()
        .map(ToString::to_string)
        .collect()
}

/// A class in the config being checked
pub struct Visited<'a> {
    /// The class at the root of the config, such as `CfgVehicles`
    pub root: &'a str,
    /// How many classes it is in
    pub depth: usize,
    /// What is written in the class itself
    pub properties: &'a [Property],
    /// The class with everything it inherits from this config
    pub resolved: &'a Resolved,
    outer_model: Option<&'a Str>,
}

impl<'a> Visited<'a> {
    /// Is a property written in the class itself?
    pub fn defines(&self, name: &str) -> bool {
        self.properties.iter().any(|property| {
            matches!(property, Property::Entry { .. })
                && property.name().as_str().eq_ignore_ascii_case(name)
        })
    }

    pub fn defines_model(&self) -> bool {
        self.defines("model") || self.defines("uniformModel")
    }

    /// The model used by the class, and the layer it is from
    ///
    /// The `ItemInfo` of vests and headgear has it as `uniformModel`.
    pub fn model(&self) -> Option<(&'a Str, usize)> {
        self.resolved
            .string("uniformModel")
            .or_else(|| self.resolved.string("model"))
    }

    /// The model used by the class, or by the class it is in
    pub fn model_or_outer(&self) -> Option<&'a Str> {
        self.model().map(|(model, _)| model).or(self.outer_model)
    }
}

/// Visit every class in a config, with its inheritance applied
pub fn visit(config: &Config, visitor: &mut impl FnMut(&Visited)) {
    // Most configs don't have any models, and resolving them is a lot more work than this
    if !uses_models(&config.0) {
        return;
    }
    let mut resolved = Resolved::default();
    resolved.add(config, 0);
    for property in &config.0 {
        if let Property::Class(class @ Class::Local { name, .. }) = property {
            visit_class(class, name.as_str(), 0, &resolved, None, visitor);
        }
    }
}

fn uses_models(properties: &[Property]) -> bool {
    properties.iter().any(|property| match property {
        Property::Entry { name, .. } => {
            name.as_str().eq_ignore_ascii_case("model")
                || name.as_str().eq_ignore_ascii_case("uniformModel")
        }
        Property::Class(class) => uses_models(class.properties()),
        _ => false,
    })
}

fn visit_class<'a>(
    class: &'a Class,
    root: &'a str,
    depth: usize,
    around: &'a Resolved,
    outer_model: Option<&'a Str>,
    visitor: &mut impl FnMut(&Visited),
) {
    let Some(resolved) = class.name().and_then(|name| around.class(name.as_str())) else {
        return;
    };
    let visited = Visited {
        root,
        depth,
        properties: class.properties(),
        resolved,
        outer_model,
    };
    visitor(&visited);
    let model = visited.model_or_outer();
    for property in class.properties() {
        if let Property::Class(inner @ Class::Local { .. }) = property {
            visit_class(inner, root, depth + 1, resolved, model, visitor);
        }
    }
}
