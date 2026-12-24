use byteorder::{LittleEndian, ReadBytesExt};
use hemtt_common::io::ReadExt;

use crate::{
    Key, Package,
    project::{InnerProject, WriteableProject},
};

#[allow(clippy::cast_sign_loss)]
/// Converts a stringtable.bin to a `WriteableProject`
///
/// # Errors
/// Returns an error if the input is not a valid derapified project or if reading fails.
pub fn derapify<I: std::io::Read + std::io::Seek>(
    package: String,
    input: &mut I,
) -> Result<WriteableProject, String> {
    let mut header = vec![0; 4];
    input.read_exact(&mut header).map_err(|e| e.to_string())?;
    if &header != b"BLMX" {
        return Err("Invalid derapified project".to_string());
    }

    let start = input.stream_position().map_err(|e| e.to_string())?;
    let length = input
        .seek(std::io::SeekFrom::End(0))
        .map_err(|e| e.to_string())?;
    input
        .seek(std::io::SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;

    let language_count = read_count(input, length)?;
    let languages = (0..language_count)
        .map(|_| input.read_cstring().map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;

    let mut offsets = Vec::with_capacity(language_count);
    let _ = input.read_i32::<LittleEndian>();
    for _ in 0..language_count {
        offsets.push(
            input
                .read_i32::<LittleEndian>()
                .map_err(|e| e.to_string())?,
        );
    }

    let key_count = read_count(input, length)?;
    let keys = (0..key_count)
        .map(|_| input.read_cstring().map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;

    let mut translations = vec![Vec::new(); language_count];
    for (i, offset) in offsets.into_iter().enumerate() {
        input
            .seek(std::io::SeekFrom::Start(offset as u64))
            .map_err(|e| e.to_string())?;
        let _ = input
            .read_i32::<LittleEndian>()
            .map_err(|e| e.to_string())?;
        translations[i] = (0..key_count)
            .map(|_| input.read_cstring().map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
    }

    let mut package = Package::new(package);

    for (i, id) in keys.iter().enumerate() {
        let mut key = Key::new(id.to_owned());
        let english = translations
            .first()
            .and_then(|t| t.get(i))
            .cloned()
            .unwrap_or_default();
        for l in 0..language_count {
            let language = languages[l].to_lowercase();
            let translation = translations[l].get(i).cloned().unwrap_or_default();
            if !translation.is_empty() && (l == 0 || translation != english) {
                key.set(&language, translation);
            }
        }
        package.add_key(key);
    }

    Ok(WriteableProject::new(
        InnerProject::new(package.name().to_owned(), vec![package]),
        vec![],
    ))
}

/// Read the number of entries in a list
///
/// Every entry is at least one byte, so a count above the length of the file is
/// from a broken file, and would otherwise be read as billions of empty strings.
fn read_count<I: std::io::Read>(input: &mut I, length: u64) -> Result<usize, String> {
    let count = input
        .read_i32::<LittleEndian>()
        .map_err(|e| e.to_string())?;
    usize::try_from(count)
        .ok()
        .filter(|count| *count as u64 <= length)
        .ok_or_else(|| format!("Invalid number of entries: {count}"))
}
