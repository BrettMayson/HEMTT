use std::io::{Read, Seek, SeekFrom};

use fs_err::File;
use git2::Repository;
use hemtt_common::{
    prefix::{FILES, Prefix},
    version::Version,
};
use hemtt_pbo::WritablePbo;
use hemtt_workspace::{
    WorkspacePath,
    addons::{Addon, Location},
};
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use vfs::{SeekAndRead, VfsFileType};

use crate::{context::Context, error::Error, progress::progress_bar, report::Report};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Should the optional and compat PBOs be collapsed into the addons folder
pub enum Collapse {
    /// Yes, used for development
    Yes,
    /// No, used for build and release
    No,
}

/// A file that is only open while it is being read
///
/// A PBO needs all of its files before it can be written, and several are built at once. Together
/// they can have more files than a process may have open, which is 256 by default on macOS.
struct PackedFile {
    path: WorkspacePath,
    size: u64,
    position: u64,
    open: Option<Box<dyn SeekAndRead + Send>>,
}

impl PackedFile {
    fn new(path: WorkspacePath) -> Result<Self, Error> {
        Ok(Self {
            size: path.metadata()?.len,
            path,
            position: 0,
            open: None,
        })
    }
}

impl Read for PackedFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let file = if let Some(file) = &mut self.open {
            file
        } else {
            let mut file = self.path.open_file().map_err(std::io::Error::other)?;
            file.seek(SeekFrom::Start(self.position))?;
            self.open.insert(file)
        };
        let read = file.read(buf)?;
        self.position += read as u64;
        if read == 0 && !buf.is_empty() {
            self.open = None;
        }
        Ok(read)
    }
}

impl Seek for PackedFile {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let position = match to {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::End(offset) => self.size.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        };
        self.position = position.ok_or(std::io::ErrorKind::InvalidInput)?;
        self.open = None;
        Ok(self.position)
    }
}

/// Builds the PBOs
///
/// # Errors
/// [`Error`] depending on the modules
/// [`Error::Io`] if the PBO fails to write
/// [`Error::Version`] if the version is invalid
/// [`Error::Git`] if the git hash is invalid
/// [`Error::Pbo`] if the PBO fails to write
pub fn build(ctx: &Context, collapse: Collapse) -> Result<Report, Error> {
    let version = ctx.config().version().get(ctx.workspace_path().vfs())?;
    let git_hash = {
        Repository::discover(".").map_or(None, |repo| {
            repo.revparse_single("HEAD").map_or(None, |rev| {
                let id = rev.id().to_string();
                Some(id)
            })
        })
    };
    let addons = ctx.addons().to_vec();
    let progress = progress_bar(addons.len() as u64).with_message("Building PBOs");
    addons
        .par_iter()
        .map(|addon| {
            internal_build(ctx, addon, collapse, &version, git_hash.as_deref())?;
            progress.inc(1);
            Ok(())
        })
        .collect::<Result<Vec<_>, Error>>()?;
    progress.finish_and_clear();
    info!("Built {} PBOs", addons.len());
    Ok(Report::new())
}

fn internal_build(
    ctx: &Context,
    addon: &Addon,
    collapse: Collapse,
    version: &Version,
    git_hash: Option<&str>,
) -> Result<(), Error> {
    let mut pbo = WritablePbo::new();
    let target = ctx.build_folder().expect("build folder exists");

    let pbo_name = addon.pbo_name(ctx.config().prefix());

    let target_pbo = {
        let mut path = match collapse {
            Collapse::No => match addon.location() {
                Location::Addons => target.join("addons").join(pbo_name),
                Location::Optionals => {
                    if ctx.config().hemtt().build().optional_mod_folders() {
                        target
                            .join("optionals")
                            .join(format!(
                                "@{}",
                                addon.pbo_name(ctx.config().hemtt().release().folder())
                            ))
                            .join("addons")
                            .join(pbo_name)
                    } else {
                        target.join(addon.location().to_string()).join(pbo_name)
                    }
                }
            },
            Collapse::Yes => target.join("addons").join(pbo_name),
        };
        path.set_extension("pbo");
        path
    };
    let Some(parent) = target_pbo.parent() else {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "target_pbo is at root",
        )));
    };
    if parent.exists() {
        debug!("{:?} already exists", parent);
    } else {
        debug!("creating {:?}", parent);
        fs_err::create_dir_all(parent)?;
    }
    debug!(
        "building {:?} => {:?}",
        addon.folder(),
        target_pbo.display()
    );

    pbo.add_property("hemtt", env!("HEMTT_VERSION"));
    pbo.add_property("version", version.to_string());

    'entries: for entry in ctx.workspace_path().join(addon.folder())?.walk_dir()? {
        if entry.metadata()?.file_type == VfsFileType::File {
            if entry.filename() == "config.cpp" && entry.parent().join("config.bin")?.exists()? {
                continue;
            }

            if entry.filename() == "addon.toml" {
                continue;
            }

            for exclude in ctx.config().files().exclude() {
                if glob::Pattern::new(exclude)?.matches(entry.as_str()) {
                    continue 'entries;
                }
            }
            if let Some(config) = addon.config() {
                for exclude in config.files().exclude() {
                    if glob::Pattern::new(exclude)?.matches(
                        entry
                            .as_str()
                            .trim_start_matches(&format!("/{}/", addon.folder())),
                    ) {
                        continue 'entries;
                    }
                }
            }

            if FILES.contains(&entry.filename().to_lowercase().as_str()) {
                let prefix =
                    Prefix::new(&entry.read_to_string()?).map_err(|e| e.in_file(entry.as_str()))?;
                pbo.add_property("prefix", prefix.to_string());
                pbo.add_property("version", version.to_string());
                if let Some(hash) = git_hash {
                    pbo.add_property("git", hash);
                }
                continue;
            }

            let file = entry
                .as_str()
                .trim_start_matches(&format!("/{}/", addon.folder()))
                .replace('/', "\\");
            trace!("adding file {:?}", file);

            pbo.add_file(file, PackedFile::new(entry)?)?;
        }
    }
    for header in ctx.config().properties() {
        pbo.add_property(header.0, header.1.clone());
    }
    if let Some(config) = addon.config() {
        for header in config.properties() {
            pbo.add_property(header.0, header.1.clone());
        }
    }
    pbo.write(&mut File::create(target_pbo)?, true)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Seek, SeekFrom};

    use hemtt_workspace::{LayerType, Workspace};

    use super::PackedFile;

    #[test]
    fn packed_file_is_only_open_while_it_is_read() {
        let _directory = hemtt_test::directory::TemporaryDirectory::new();
        fs_err::write("file.txt", "0123456789").expect("write");
        let root = std::env::current_dir().expect("current dir");
        let path = Workspace::builder()
            .physical(&root, LayerType::Source)
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("workspace")
            .join("file.txt")
            .expect("path");

        let mut file = PackedFile::new(path).expect("file exists");
        assert_eq!(file.seek(SeekFrom::End(0)).expect("seek"), 10);
        assert!(file.open.is_none());
        file.rewind().expect("rewind");
        for _ in 0..2 {
            let mut content = String::new();
            file.read_to_string(&mut content).expect("read");
            assert_eq!(content, "0123456789");
            assert!(file.open.is_none(), "closed at the end");
            file.rewind().expect("rewind");
        }

        let mut two = [0; 2];
        file.seek(SeekFrom::Start(3)).expect("seek");
        file.read_exact(&mut two).expect("read");
        assert_eq!(&two, b"34");
        file.seek(SeekFrom::Current(1)).expect("seek");
        file.read_exact(&mut two).expect("read");
        assert_eq!(&two, b"67");
        assert!(file.seek(SeekFrom::Current(-20)).is_err());
    }
}
