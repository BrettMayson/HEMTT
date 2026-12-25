use std::{
    collections::{HashMap, HashSet},
    env::temp_dir,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

use hemtt_common::steam;
use hemtt_pbo::ReadablePbo;
use tracing::{error, info};
use vfs::{AltrootFS, PhysicalFS, VfsPath};

use super::Error;

const DIRS: [&str; 14] = [
    "Addons",
    "AoW/Addons",
    "Argo/Addons",
    "Contact/Addons",
    "Curator/Addons",
    "Enoch/Addons",
    "Expansion/Addons",
    "Heli/Addons",
    "Jets/Addons",
    "Kart/Addons",
    "Mark/Addons",
    "Orange/Addons",
    "Tacops/Addons",
    "Tank/Addons",
];

#[derive(Debug, PartialEq, Eq)]
pub enum PDrive {
    /// A P drive exists with the a3 folder
    Tools(VfsPath, PathBuf),
    /// A P drive does not exist, but Arma 3 is installed and will be used on demand
    OnDemand(PDriveOnDemand),
}

impl PDrive {
    #[must_use]
    /// Get the path to the a3 folder
    ///
    /// # Panics
    /// Panics if the vfs fails to manage paths
    pub fn path_to(&self, path: &str) -> Option<VfsPath> {
        match self {
            Self::Tools(vfs, _) => {
                let path = vfs.join(path).ok()?;
                if path
                    .exists()
                    .expect("vfs should be able to check if path exists")
                {
                    Some(path)
                } else {
                    None
                }
            }
            Self::OnDemand(p) => p.path_to(path),
        }
    }

    #[must_use]
    /// Check if a file of the game exists, without extracting it
    ///
    /// `None` if the folder after `a3` isn't known either. It can be from a DLC that isn't installed.
    pub fn contains(&self, path: &str) -> Option<bool> {
        let path = path.replace('\\', "/").to_lowercase();
        let path = path.trim_start_matches('/');
        let (folder, _) = path.strip_prefix("a3/")?.split_once('/')?;
        match self {
            Self::Tools(_, a3) => {
                let mut current = a3.clone();
                for (depth, part) in path.split('/').skip(1).enumerate() {
                    let Some(next) = find_insensitive(&current, part) else {
                        return (depth > 0).then_some(false);
                    };
                    current = next;
                }
                Some(true)
            }
            Self::OnDemand(p) => p.contains(folder, &path["a3/".len() + folder.len() + 1..]),
        }
    }

    #[must_use]
    /// Get the path to the a3 folder for linking
    pub fn link(&self) -> PathBuf {
        match self {
            Self::Tools(_, p) => p.clone(),
            Self::OnDemand(p) => p.real_root.clone().join("a3"),
        }
    }
}

/// Find an entry of a folder, the case can be different
fn find_insensitive(folder: &Path, name: &str) -> Option<PathBuf> {
    let exact = folder.join(name);
    if exact.exists() {
        return Some(exact);
    }
    fs_err::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .find(|entry| entry.file_name().eq_ignore_ascii_case(name))
        .map(|entry| entry.path())
}

type Contents = HashMap<PathBuf, Option<HashSet<String>>>;

/// The files in each PBO that was used, in lowercase. `None` if it can't be read
static CONTENTS: LazyLock<Mutex<Contents>> = LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, PartialEq, Eq)]
pub struct PDriveOnDemand {
    real_root: PathBuf,
    root: VfsPath,
    /// The PBOs of the game, by their name in lowercase
    cache: HashMap<String, PathBuf>,
}

impl PDriveOnDemand {
    fn new(p: &Path) -> Result<Self, Error> {
        let path = temp_dir().join("hemtt_pdrive");
        if !path.exists() {
            fs_err::create_dir_all(&path)?;
        }
        Ok(Self {
            real_root: path.clone(),
            root: AltrootFS::new(PhysicalFS::new(path).into()).into(),
            cache: {
                let mut cache = HashMap::new();
                for dir in &DIRS {
                    // Not every DLC has to be installed
                    let dir = p.join(dir);
                    if !dir.is_dir() {
                        continue;
                    }
                    for addon in fs_err::read_dir(dir)? {
                        let addon = addon?;
                        let path = addon.path();
                        if path.is_file() {
                            if path.extension().unwrap_or_default() != "pbo" {
                                continue;
                            }
                            cache.insert(
                                path.file_stem()
                                    .expect("file stem should be able to be extracted from path")
                                    .to_string_lossy()
                                    .to_lowercase(),
                                path,
                            );
                        }
                    }
                }
                cache
            },
        })
    }

    /// Check if a file is in a PBO, both in lowercase. `None` if there is no such PBO
    fn contains(&self, pbo: &str, file: &str) -> Option<bool> {
        let path = self.cache.get(pbo)?;
        CONTENTS
            .lock()
            .expect("not poisoned")
            .entry(path.clone())
            .or_insert_with(|| {
                let pbo = ReadablePbo::from(BufReader::new(File::open(path).ok()?)).ok()?;
                Some(
                    pbo.files()
                        .iter()
                        .map(|header| header.filename().replace('\\', "/").to_lowercase())
                        .collect(),
                )
            })
            .as_ref()
            .map(|files| files.contains(file))
    }

    fn path_to(&self, path: &str) -> Option<VfsPath> {
        if self
            .root
            .join(path)
            .expect("path can be joined")
            .exists()
            .expect("path exists")
        {
            return Some(self.root.join(path).expect("path can be joined"));
        }
        let parts = path.split('/').collect::<Vec<_>>();
        let pbo_name = parts.get(2)?.to_lowercase();
        if let Some(p) = self.cache.get(&pbo_name) {
            let source = parts[3..].join("/");
            let dest = parts.join("/");
            let dest_path = self.root.join(dest).expect("path can be joined");
            if dest_path.exists().expect("path exists") {
                return Some(dest_path);
            }
            let mut pbo = ReadablePbo::from(File::open(p).ok()?).ok()?;
            let mut file = pbo.file(&source).ok()??;
            let _ = dest_path.parent().create_dir_all();
            if let Err(e) = std::io::copy(
                &mut file,
                &mut dest_path.create_file().expect("file can be created"),
            ) {
                error!("Failed to extract file from PBO: {}", e);
                return None;
            }
            return Some(dest_path);
        }
        None
    }
}

/// Search for the P drive, returns a `VfsPath` and the path to the a3 folder if found
///
/// # Panics
/// Panics if the vfs fails to manage paths
pub fn search() -> Option<PDrive> {
    // Check if a P drive exists with the a3 folder
    let path = Path::new("P:\\a3");
    if path.is_dir() {
        return Some(PDrive::Tools(
            AltrootFS::new(PhysicalFS::new("P:/").into()).into(),
            path.to_path_buf(),
        ));
    }

    if let Some(pdrive) = search_documents().or_else(search_tools) {
        return Some(pdrive);
    }

    // Check if Arma 3 is installed and use it on demand
    if let Some(arma3_path) = steam::find_arma3() {
        info!("Using Arma 3 on demand as P drive");
        return Some(PDrive::OnDemand(
            PDriveOnDemand::new(&arma3_path).expect("on demand pdrive"),
        ));
    }

    None
}

/// Check if the P drive exists, unmapped, at ~/Documents/Arma 3 Projects
fn search_documents() -> Option<PDrive> {
    extracted(dirs::document_dir()?.join("Arma 3 Projects"))
}

/// Look up the arma 3 tools, check for a custom P drive mapping
fn search_tools() -> Option<PDrive> {
    let tools_path = steam::find_app(233_800)?;
    let settings = fs_err::read_to_string(tools_path.join("settings.ini")).ok()?;
    let mut using_user_path = false;
    let mut pdrive_path = None;
    for line in settings.lines() {
        if line == "P_DriveUser=1" {
            using_user_path = true;
        } else if let Some(path) = line.strip_prefix("P_DrivePath=")
            && using_user_path
        {
            pdrive_path = Some(PathBuf::from(path));
        }
    }
    extracted(tools_path.join(pdrive_path?))
}

/// A folder that is used as the P drive, if it has the a3 folder
fn extracted(path: PathBuf) -> Option<PDrive> {
    let path_a3 = path.join("a3");
    path_a3
        .is_dir()
        .then(|| PDrive::Tools(AltrootFS::new(PhysicalFS::new(path).into()).into(), path_a3))
}

#[cfg(test)]
mod tests {
    use super::{PDrive, PDriveOnDemand, extracted};
    use hemtt_pbo::WritablePbo;

    /// Like most installations, without every DLC
    #[test]
    fn on_demand() {
        let _directory = hemtt_test::directory::TemporaryDirectory::new();
        let directory = std::env::current_dir().expect("has a current directory");
        let addons = directory.join("Curator/Addons");
        fs_err::create_dir_all(&addons).expect("can create folders");
        let mut pbo = WritablePbo::new();
        pbo.add_file("Data\\Logo_ca.paa", std::io::Cursor::new(vec![1, 2, 3]))
            .expect("can add file");
        pbo.write(
            &mut fs_err::File::create(addons.join("UI_F_Test.pbo")).expect("can create"),
            true,
        )
        .expect("can write");
        let pdrive = PDrive::OnDemand(PDriveOnDemand::new(&directory).expect("works without DLC"));
        assert_eq!(
            pdrive.contains(r"\a3\ui_f_test\data\logo_ca.paa"),
            Some(true)
        );
        assert_eq!(pdrive.contains(r"a3\ui_f_test\data\logo.paa"), Some(false));
        assert_eq!(pdrive.contains(r"a3\other\data\logo.paa"), None);
        assert_eq!(pdrive.contains(r"z\ui_f_test\data\logo.paa"), None);
    }

    #[test]
    fn tools() {
        let _directory = hemtt_test::directory::TemporaryDirectory::new();
        let directory = std::env::current_dir().expect("has a current directory");
        assert!(extracted(directory.clone()).is_none());
        let folder = directory.join("a3/UI_F/Data");
        fs_err::create_dir_all(&folder).expect("can create folders");
        fs_err::write(folder.join("logo_ca.paa"), [1]).expect("can write");
        let pdrive = extracted(directory).expect("has an a3 folder");
        assert_eq!(pdrive.contains(r"\a3\ui_f\data\Logo_ca.paa"), Some(true));
        assert_eq!(pdrive.contains(r"a3\ui_f\data\logo.paa"), Some(false));
        assert_eq!(pdrive.contains(r"a3\other\data\logo.paa"), None);
    }
}
