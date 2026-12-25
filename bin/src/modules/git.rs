use std::path::{Path, PathBuf};

use git2::{Repository, Status};

use crate::{Error, context::Context, modules::Module, report::Report};

#[derive(Default)]
pub struct Git;
impl Module for Git {
    fn name(&self) -> &'static str {
        "git"
    }

    fn check(&self, ctx: &Context) -> Result<Report, Error> {
        if let Ok(repo) = Repository::discover(".") {
            for entry in walkdir::WalkDir::new(ctx.project_folder()) {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy();
                if name.ends_with(".hemttprivatekey") || name.ends_with(".biprivatekey") {
                    check_key(&repo, entry.path())?;
                }
            }
        } else if ctx.config().version().git_hash().is_some() {
            return Err(Error::NotInGitRepository(
                "Version is set to use git hash".to_string(),
            ));
        }

        let gitignore = ctx.project_folder().join(".gitignore");
        if gitignore.exists() {
            let mut search = false;
            let content = fs_err::read_to_string(&gitignore)?;
            if !content.contains(".hemttprivatekey") {
                warn!(".hemttprivatekey is not in your .gitignore file.");
                search = true;
            }
            if !content.contains(".biprivatekey") {
                warn!(".biprivatekey is not in your .gitignore file.");
                search = true;
            }
            if search {
                // Check for any file with a .hemttprivatekey or .biprivatekey extension in the current directory and subdirectories
                for entry in walkdir::WalkDir::new(ctx.project_folder()) {
                    let entry = entry?;
                    let path = entry.path();
                    if path.is_file()
                        && let Some(ext) = path.extension()
                        && (ext == "hemttprivatekey" || ext == "biprivatekey")
                    {
                        return Err(Error::PrivateKey(format!(
                            "You have private key files in your project directory: {}
These files are not ignored by git, which is a serious security risk.
Add `*.hemttprivatekey` and `*.biprivatekey` to `.gitignore`.",
                            path.display()
                        )));
                    }
                }
            }
        }

        Ok(Report::new())
    }
}

/// Refuse a private key that git knows about, as anyone with the repository could have a copy
fn check_key(repo: &Repository, key: &Path) -> Result<(), Error> {
    let Some(path) = path_in_repo(repo, key)? else {
        return Ok(());
    };
    let advice = if was_committed(repo, &path)? {
        "The key has been committed to the repository history. You must consider the key compromised, and generate a new one."
    } else if matches!(
        repo.status_file(&path),
        Ok(Status::IGNORED | Status::WT_NEW)
    ) {
        return Ok(());
    } else {
        "The key has not been committed yet. Unstage it with `git rm --cached`, and add it to `.gitignore`."
    };
    Err(Error::PrivateKey(format!(
        "You are tracking a private key in git: {}
This is a serious security risk, as anyone with access to the repository will be able to sign PBOs as you.
{advice}
HEMTT will refuse to build until this is resolved.",
        key.display()
    )))
}

/// The path relative to the root of the repository, which may be above the project
fn path_in_repo(repo: &Repository, path: &Path) -> Result<Option<PathBuf>, Error> {
    let Some(root) = repo.workdir() else {
        return Ok(None);
    };
    let root = fs_err::canonicalize(root)?;
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(None);
    };
    let folder = fs_err::canonicalize(folder)?;
    Ok(folder
        .strip_prefix(root)
        .ok()
        .map(|folder| folder.join(name)))
}

/// Is the file in any commit leading to the current one
fn was_committed(repo: &Repository, path: &Path) -> Result<bool, Error> {
    // There are no commits yet
    if repo.head().is_err() {
        return Ok(false);
    }
    let mut revwalk = repo.revwalk()?;
    revwalk.push_head()?;
    Ok(revwalk.any(|oid| {
        oid.and_then(|oid| repo.find_commit(oid))
            .and_then(|commit| commit.tree())
            .is_ok_and(|tree| tree.get_path(path).is_ok())
    }))
}
