use std::{
    io::{Cursor, Seek, Write},
    path::PathBuf,
};

use fs_err::File;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use walkdir::WalkDir;
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{context::Context, error::Error, progress::progress_bar, report::Report};

/// How many bytes of files are compressed at once, they stay in memory until they are written
const COMPRESS_AT_ONCE: u64 = 512 * 1024 * 1024;

enum Entry {
    File(String, PathBuf, u64),
    Directory(String),
}

impl Entry {
    const fn size(&self) -> u64 {
        match self {
            Self::File(_, _, size) => *size,
            Self::Directory(_) => 0,
        }
    }

    fn write<W: Write + Seek>(
        &self,
        zip: &mut ZipWriter<W>,
        options: SimpleFileOptions,
    ) -> Result<(), Error> {
        match self {
            Self::File(name, path, _) => {
                zip.start_file(name.as_str(), options)?;
                std::io::copy(&mut File::open(path)?, zip)?;
            }
            Self::Directory(name) => zip.add_directory(name.as_str(), options)?,
        }
        Ok(())
    }
}

/// How many of the first entries have at most `limit` bytes together, always at least one
fn fit(entries: &[Entry], limit: u64) -> usize {
    let mut total = 0;
    entries
        .iter()
        .take_while(|entry| {
            total += entry.size();
            total <= limit
        })
        .count()
        .max(1)
}

/// Write the entries to the zip in order, compressing several at the same time
fn write_entries<W: Write + Seek>(
    mut zip: ZipWriter<W>,
    mut entries: &[Entry],
    options: SimpleFileOptions,
    limit: u64,
    done: impl Fn() + Sync,
) -> Result<W, Error> {
    while !entries.is_empty() {
        let (batch, rest) = entries.split_at(fit(entries, limit));
        entries = rest;
        if let [entry] = batch {
            // may be too large to keep in memory
            entry.write(&mut zip, options)?;
            done();
            continue;
        }
        let compressed = batch
            .par_iter()
            .map(|entry| {
                let mut part = ZipWriter::new(Cursor::new(Vec::new()));
                entry.write(&mut part, options)?;
                done();
                Ok(part.finish_into_readable()?)
            })
            .collect::<Result<Vec<_>, Error>>()?;
        for part in compressed {
            zip.merge_archive(part)?;
        }
    }
    Ok(zip.finish()?)
}

/// Creates the release zips
///
/// # Errors
/// [`Error`] depending on the modules
/// [`Error::Zip`] if the zip fails to create
/// [`Error::Io`] if the zip fails to write
/// [`Error::Version`] if the version is invalid
///
/// # Panics
/// If we are somehow not in the HEMTT folder
pub fn release(ctx: &Context) -> Result<Report, Error> {
    let output = ctx.project_folder().join("releases");
    trace!("using releases folder: {:?}", output.display());
    if !output.exists() {
        fs_err::create_dir_all(&output)?;
    }
    let output = output
        .join(format!("{}-latest", ctx.config().prefix()))
        .with_extension("zip");
    let options = SimpleFileOptions::default().compression_level(Some(9));

    debug!("creating release at {:?}", output.display());
    let mut to_write = Vec::new();
    for entry in WalkDir::new(ctx.build_folder().expect("build folder exists")) {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if path.is_dir() {
            let path = path
                .strip_prefix(ctx.build_folder().expect("build folder exists"))
                .expect("We are in the HEMTT folder, the prefix should always exist")
                .display()
                .to_string();
            if path.is_empty() {
                continue;
            }
            let dir = format!(
                "@{}/{}",
                ctx.config().hemtt().release().folder(),
                path.replace('\\', "/")
            );
            trace!("zip: creating directory {:?}", dir);
            to_write.push(Entry::Directory(dir));
            continue;
        }
        let name = path
            .strip_prefix(ctx.build_folder().expect("build folder exists"))
            .expect("We are in the HEMTT folder, the prefix should always exist");
        let file = format!(
            "@{}/{}",
            ctx.config().hemtt().release().folder(),
            name.display().to_string().replace('\\', "/")
        );
        trace!("zip: adding file {:?}", file);
        to_write.push(Entry::File(
            file,
            path.to_owned(),
            fs_err::metadata(path)?.len(),
        ));
    }
    let progress = progress_bar(to_write.len() as u64).with_message("Creating release");
    write_entries(
        ZipWriter::new(File::create(&output)?),
        &to_write,
        options,
        COMPRESS_AT_ONCE,
        || progress.inc(1),
    )?;
    progress.finish_and_clear();
    info!("Created release: {}", output.display());
    fs_err::copy(&output, {
        let mut output = output.clone();
        output.set_file_name(format!(
            "{}-{}.zip",
            ctx.config().prefix(),
            ctx.config().version().get(ctx.workspace_path().vfs())?
        ));
        info!("Created release: {}", output.display());
        output
    })?;
    Ok(Report::new())
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read};

    use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

    use super::{Entry, fit, write_entries};

    #[test]
    fn batches_stay_under_the_limit() {
        let entries = [40, 60, 1, 500, 1]
            .map(|size| Entry::File(String::new(), std::path::PathBuf::new(), size));
        assert_eq!(fit(&entries, 100), 2);
        assert_eq!(fit(&entries[2..], 100), 1);
        assert_eq!(fit(&entries[3..], 100), 1, "too large, but still written");
        assert_eq!(fit(&entries, 1000), 5);
    }

    #[test]
    fn same_order_and_content_for_any_limit() {
        let _directory = hemtt_test::directory::TemporaryDirectory::new();
        let mut entries = vec![Entry::Directory("@tst/addons".to_string())];
        for i in 0..20_u8 {
            let path = std::env::current_dir()
                .expect("current dir")
                .join(format!("{i}.pbo"));
            fs_err::write(&path, vec![i; usize::from(i) * 100]).expect("write");
            entries.push(Entry::File(
                format!("@tst/addons/{i}.pbo"),
                path,
                u64::from(i) * 100,
            ));
        }
        for limit in [0, 1000, 5000, u64::MAX] {
            let zip = write_entries(
                ZipWriter::new(Cursor::new(Vec::new())),
                &entries,
                SimpleFileOptions::default(),
                limit,
                || {},
            )
            .expect("written");
            let mut zip = ZipArchive::new(zip).expect("valid zip");
            assert_eq!(zip.len(), 21);
            assert!(zip.by_index(0).expect("directory").is_dir());
            for i in 0..20_u8 {
                let mut file = zip.by_index(usize::from(i) + 1).expect("file");
                assert_eq!(
                    file.name().expect("name"),
                    format!("@tst/addons/{i}.pbo").as_str()
                );
                let mut content = Vec::new();
                file.read_to_end(&mut content).expect("read");
                assert_eq!(content, vec![i; usize::from(i) * 100]);
            }
        }
    }
}
