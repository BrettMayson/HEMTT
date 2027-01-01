use std::collections::HashSet;
use std::fmt::Display;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, RwLock};

use fs_err::DirEntry;
use hemtt_common::config::AddonConfig;
use hemtt_common::prefix::{FILES, Prefix};
use hemtt_common::version::Version;
use tracing::{trace, warn};

use crate::WorkspacePath;
use crate::position::Position;
use crate::remote_exec::RemoteExec;
use crate::reporting::{Code, Mapping, Processed, Suppression};

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum Error {
    #[error("Addon duplicated with different case: {0}, {1}")]
    NameDuplicate(String, String),
    #[error("Addon present in addons and optionals: {0}")]
    Duplicate(String),
    #[error("Invalid addon location: {0}")]
    LocationInvalid(String),
    #[error("Optional addon not found: {0}")]
    OptionalNotFound(String),
    #[error("Addon not found: {0}")]
    AddonNotFound(String),
    #[error("Addon prefix not found: {0}")]
    PrefixMissing(String),
}

#[derive(Debug, Clone)]
pub struct Addon {
    name: String,
    location: Location,
    config: Option<AddonConfig>,
    prefix: Prefix,
    build_data: BuildData,
}

impl Addon {
    /// Create a new addon
    ///
    /// # Errors
    /// - [`Error::AddonPrefixMissing`] if the prefix is missing
    /// - [`std::io::Error`] if the addon.toml file cannot be read
    /// - [`toml::de::Error`] if the addon.toml file is invalid
    /// - [`std::io::Error`] if the prefix file cannot be read
    pub fn new(root: &Path, name: String, location: Location) -> Result<Self, crate::error::Error> {
        let path = root.join(location.to_string()).join(&name);
        Ok(Self {
            config: {
                let path = path.join("addon.toml");
                if path.exists() {
                    Some(AddonConfig::from_file(&path)?)
                } else {
                    None
                }
            },
            prefix: {
                // Match the file name regardless of case, `$PBOPREFIX$.txt` is common
                // and would not be found on a case-sensitive filesystem otherwise
                let mut found: Vec<(usize, PathBuf)> = fs_err::read_dir(&path)?
                    .filter_map(Result::ok)
                    .filter(|e| e.path().is_file())
                    .filter_map(|e| {
                        let file_name = e.file_name().to_string_lossy().to_lowercase();
                        FILES
                            .iter()
                            .position(|f| *f == file_name)
                            .map(|i| (i, e.path()))
                    })
                    .collect();
                // The order of `FILES` decides which wins if there are several
                found.sort();
                let Some((_, file)) = found.into_iter().next() else {
                    return Err(Error::PrefixMissing(name).into());
                };
                let content = fs_err::read_to_string(&file)?;
                Prefix::new(&content).map_err(|e| {
                    e.in_file(
                        &file
                            .strip_prefix(root)
                            .unwrap_or(&file)
                            .display()
                            .to_string(),
                    )
                })?
            },
            location,
            name,
            build_data: BuildData::new(),
        })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn pbo_name(&self, prefix: &str) -> String {
        format!("{prefix}_{}", self.name)
    }

    #[must_use]
    pub const fn location(&self) -> &Location {
        &self.location
    }

    #[must_use]
    pub const fn prefix(&self) -> &Prefix {
        &self.prefix
    }

    #[must_use]
    /// The addon's path from the root
    /// addons/foobar
    /// optionals/foobar
    pub fn folder(&self) -> String {
        format!("{}/{}", self.location, self.name)
    }

    #[must_use]
    /// The addon's path from the root, as a `PathBuf`
    pub fn folder_pathbuf(&self) -> PathBuf {
        PathBuf::from(self.location.to_string()).join(&self.name)
    }

    #[must_use]
    pub const fn config(&self) -> Option<&AddonConfig> {
        self.config.as_ref()
    }

    #[must_use]
    pub const fn build_data(&self) -> &BuildData {
        &self.build_data
    }

    /// Scan for addons in both locations
    ///
    /// # Errors
    /// - [`Error::AddonLocationInvalid`] if a location is invalid
    /// - [`Error::AddonLocationInvalid`] if a folder name is invalid
    pub fn scan(root: &Path) -> Result<Vec<Self>, crate::error::Error> {
        let mut addons = Vec::new();
        for location in [Location::Addons, Location::Optionals] {
            if let Some(scanned) = location.scan(root)? {
                addons.extend(scanned);
            }
        }
        for addon in &addons {
            // I thought about creating a setting for this, but I don't want
            // it to end up in some HEMTT template that everyone just copies
            // and becomes irrelevant. I don't like this solutution either,
            // but I dislike it slightly less.
            if addon.name().to_lowercase() != addon.name() && !addon.name().starts_with("CUP_") {
                warn!(
                    "Addon name {} is not lowercase, it is highly recommended to use lowercase names",
                    addon.name()
                );
            }
            if let Some(a) = addons
                .iter()
                .find(|a| a.name().eq_ignore_ascii_case(addon.name()) && a.name() != addon.name())
            {
                return Err(crate::error::Error::Addon(Error::NameDuplicate(
                    addon.name().to_string(),
                    a.name().to_string(),
                )));
            }
            if addons.iter().any(|a| {
                a.name().eq_ignore_ascii_case(addon.name()) && a.location() != addon.location()
            }) {
                return Err(crate::error::Error::Addon(Error::Duplicate(
                    addon.name().to_string(),
                )));
            }
        }
        Ok(addons)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Location {
    Addons,
    Optionals,
}

impl Location {
    /// Scan for addons in this location
    ///
    /// # Errors
    /// - [`Error::AddonLocationInvalid`] if a folder name is invalid
    pub fn scan(self, root: &Path) -> Result<Option<Vec<Addon>>, crate::error::Error> {
        let folder = root.join(self.to_string());
        if !folder.exists() {
            return Ok(None);
        }
        trace!("Scanning {} for addons", folder.display());
        fs_err::read_dir(folder)?
            .collect::<std::io::Result<Vec<DirEntry>>>()?
            .iter()
            .map(fs_err::DirEntry::path)
            .filter(|file_or_dir| file_or_dir.is_dir())
            .map(|file| {
                let Some(name) = file.file_name() else {
                    return Err(crate::error::Error::Addon(Error::LocationInvalid(
                        file.display().to_string(),
                    )));
                };
                let Some(name) = name.to_str() else {
                    return Err(crate::error::Error::Addon(Error::LocationInvalid(
                        file.display().to_string(),
                    )));
                };
                Addon::new(root, name.to_string(), self)
            })
            .collect::<Result<Vec<Addon>, crate::error::Error>>()
            .map(Some)
    }
}

impl FromStr for Location {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        match s {
            "addons" => Ok(Self::Addons),
            "optionals" => Ok(Self::Optionals),
            _ => Err(Error::LocationInvalid(s.to_string())),
        }
    }
}

impl Display for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            match self {
                Self::Addons => "addons",
                Self::Optionals => "optionals",
            }
        )
    }
}

type RequiredVersion = (Version, WorkspacePath, Range<usize>);
pub type Localizations = Vec<(String, Position)>;
pub type UsedFunctions = Vec<(String, Position, Mapping, Mapping, WorkspacePath)>;
pub type DefinedFunctions = HashSet<(String, Arc<str>)>;
pub type MagazineWellInfo = (Vec<String>, Vec<(String, Arc<dyn Code>)>);

/// A place in a file
pub type SourceSpan = (WorkspacePath, Range<usize>);

#[derive(Debug, Clone, Default)]
/// The addons a config defines and requires, and the classes it uses
///
/// Names are in lowercase
pub struct ConfigDependencies {
    /// The folder `CfgPatches` is in
    pub folder: Option<WorkspacePath>,
    /// The classes in `CfgPatches`, with what they require
    pub patches: Vec<(String, Vec<(String, SourceSpan)>)>,
    /// Classes with a body, and the class at the root of the config they are in
    pub defined: HashSet<(String, String)>,
    /// External classes, and the class at the root of the config they are in
    pub external: Vec<((String, String), SourceSpan)>,
}

#[derive(Debug, Clone)]
/// The functions that a file mentions, in code or in strings
///
/// Where a function is defined is not a mention. Names are in lowercase.
pub struct MentionedFunctions {
    pub file: WorkspacePath,
    /// If the header of the file says that it is public
    pub public: bool,
    pub names: HashSet<String>,
}

impl MentionedFunctions {
    /// The names of functions in any text
    pub fn find(text: &str) -> impl Iterator<Item = String> + '_ {
        text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|word| {
                word.as_bytes()
                    .windows(5)
                    .any(|part| part.eq_ignore_ascii_case(b"_fnc_"))
            })
            .map(str::to_ascii_lowercase)
    }
}

#[derive(Debug, Clone)]
/// SQF in a string of a config
pub struct QuotedCode {
    processed: Arc<Processed>,
    event: Option<String>,
}

impl QuotedCode {
    #[must_use]
    /// `event` is for a string that is only code if there is a UI event with that name
    pub const fn new(processed: Arc<Processed>, event: Option<String>) -> Self {
        Self { processed, event }
    }

    #[must_use]
    pub const fn processed(&self) -> &Arc<Processed> {
        &self.processed
    }

    #[must_use]
    /// The lowercase name of the UI event that has to exist for this to be code, without the `on`
    ///
    /// `None` if it is always code
    pub fn event(&self) -> Option<&str> {
        self.event.as_deref()
    }
}

#[derive(Debug, Clone, Default)]
pub struct BuildData {
    required_version: Arc<RwLock<Option<RequiredVersion>>>,
    localizations: Arc<Mutex<Localizations>>,
    remote_exec: Arc<Mutex<RemoteExec>>,
    functions_defined: Arc<Mutex<DefinedFunctions>>,
    functions_used: Arc<Mutex<UsedFunctions>>,
    functions_mentioned: Arc<Mutex<Vec<MentionedFunctions>>>,
    magazine_well_info: Arc<Mutex<MagazineWellInfo>>,
    quoted_code: Arc<Mutex<Vec<QuotedCode>>>,
    config_dependencies: Arc<Mutex<Vec<ConfigDependencies>>>,
    suppressions: Arc<Mutex<Vec<Suppression>>>,
}

impl BuildData {
    #[must_use]
    pub fn new() -> Self {
        Self {
            required_version: Arc::new(RwLock::new(None)),
            localizations: Arc::new(Mutex::new(Vec::new())),
            remote_exec: Arc::default(),
            functions_defined: Arc::new(Mutex::new(HashSet::new())),
            functions_used: Arc::new(Mutex::new(Vec::new())),
            functions_mentioned: Arc::new(Mutex::new(Vec::new())),
            magazine_well_info: Arc::new(Mutex::new((Vec::new(), Vec::new()))),
            quoted_code: Arc::new(Mutex::new(Vec::new())),
            config_dependencies: Arc::new(Mutex::new(Vec::new())),
            suppressions: Arc::default(),
        }
    }

    #[must_use]
    /// Fetches the required version
    ///
    /// Does not lock, the value is only accurate at the time of calling
    /// but it shouldn't change during normal HEMTT usage
    ///
    /// # Panics
    /// Panics if the lock is poisoned
    pub fn required_version(&self) -> Option<RequiredVersion> {
        self.required_version
            .read()
            .expect("the required version lock is poisoned")
            .clone()
    }

    /// Sets the required version
    ///
    /// # Panics
    /// Panics if the lock is poisoned
    pub fn set_required_version(&self, version: Version, file: WorkspacePath, line: Range<usize>) {
        let mut required = self
            .required_version
            .write()
            .expect("the required version lock is poisoned");
        // An addon can contain several config.cpp files and they are rapified in parallel,
        // keep the highest instead of whichever finishes last
        if required
            .as_ref()
            .is_none_or(|(current, _, _)| version > *current)
        {
            *required = Some((version, file, line));
        }
    }

    #[must_use]
    /// Fetches the localizations
    pub fn localizations(&self) -> Arc<Mutex<Localizations>> {
        self.localizations.clone()
    }
    #[must_use]
    /// Fetches the rules and uses of `remoteExec`
    pub fn remote_exec(&self) -> Arc<Mutex<RemoteExec>> {
        self.remote_exec.clone()
    }
    #[must_use]
    /// Fetches the used functions
    pub fn functions_used(&self) -> Arc<Mutex<UsedFunctions>> {
        self.functions_used.clone()
    }
    #[must_use]
    /// Fetches the functions that each file mentions
    pub fn functions_mentioned(&self) -> Arc<Mutex<Vec<MentionedFunctions>>> {
        self.functions_mentioned.clone()
    }
    #[must_use]
    /// Fetches the defined functions
    pub fn functions_defined(&self) -> Arc<Mutex<DefinedFunctions>> {
        self.functions_defined.clone()
    }
    #[must_use]
    /// Fetches the `MagazineWellInfos` (tuple of missing mag and error)
    pub fn magazine_well_info(&self) -> Arc<Mutex<MagazineWellInfo>> {
        self.magazine_well_info.clone()
    }
    #[must_use]
    /// Fetches the quoted code
    pub fn quoted_code(&self) -> Arc<Mutex<Vec<QuotedCode>>> {
        self.quoted_code.clone()
    }
    #[must_use]
    /// Fetches the dependencies of each config in the addon
    pub fn config_dependencies(&self) -> Arc<Mutex<Vec<ConfigDependencies>>> {
        self.config_dependencies.clone()
    }

    /// Adds where lints are suppressed in a file of the addon
    ///
    /// # Panics
    /// Panics if the lock is poisoned
    pub fn add_suppressions(&self, suppressions: Vec<Suppression>) {
        self.suppressions
            .lock()
            .expect("the suppressions lock is poisoned")
            .extend(suppressions);
    }

    #[must_use]
    /// Fetches where lints are suppressed in the files of the addon
    ///
    /// # Panics
    /// Panics if the lock is poisoned
    pub fn suppressions(&self) -> Vec<Suppression> {
        self.suppressions
            .lock()
            .expect("the suppressions lock is poisoned")
            .clone()
    }
}

mod test_helper {
    impl super::Addon {
        #[must_use]
        /// # Panics
        /// Panics if the prefix cannot be created
        pub fn test_addon() -> Self {
            Self {
                name: "test".to_string(),
                location: super::Location::Addons,
                config: None,
                prefix: super::Prefix::new("test").expect("test prefix"),
                build_data: super::BuildData::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    pub fn location_from_str() {
        assert_eq!("addons".parse(), Ok(super::Location::Addons));
        assert_eq!("optionals".parse(), Ok(super::Location::Optionals));
        assert_eq!(
            "foobar".parse::<super::Location>(),
            Err(super::Error::LocationInvalid("foobar".to_string()))
        );
    }
}
