//! The converted copies of Audio models, for `slimllm doctor`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{AudioLine, Level};

pub(super) fn converted_folder_line(models_dir: &Path) -> Option<AudioLine> {
    let converted = models_dir.join("converted");
    if !converted.exists() {
        return None;
    }
    match count_safetensors(&converted) {
        Ok(count) => Some(AudioLine::new(
            Level::Ok,
            "audio converted files",
            format!(
                "{} exists and is readable; {count} safetensors file(s)",
                converted.display()
            ),
            "",
        )),
        Err(error) => Some(AudioLine::new(
            Level::Fail,
            "audio converted files",
            format!("cannot read {}: {error}", converted.display()),
            "check read permissions for the converted folder under [audio] models_dir",
        )),
    }
}

fn count_safetensors(root: &Path) -> io::Result<usize> {
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "converted path is not a folder",
        ));
    }
    let mut pending = vec![PathBuf::from(root)];
    let mut count = 0usize;
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "safetensors")
            {
                count += 1;
            }
        }
    }
    Ok(count)
}
