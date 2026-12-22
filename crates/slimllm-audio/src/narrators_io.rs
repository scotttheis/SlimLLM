//! Versioned JSON persistence for the narrator store.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::{AudioError, Result};
use crate::narrators::{NARRATOR_FORMAT_VERSION, Narrator};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NarratorFile {
    format_version: u32,
    #[serde(default)]
    narrators: Vec<Narrator>,
}

#[derive(Serialize)]
struct NarratorFileRef<'a> {
    format_version: u32,
    narrators: &'a [Narrator],
}

pub(super) fn read(path: &Path) -> Result<Option<Vec<Narrator>>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(import_error(path, error)),
    };
    let file: NarratorFile =
        serde_json::from_slice(&bytes).map_err(|error| import_error(path, error))?;
    if file.format_version != NARRATOR_FORMAT_VERSION {
        return Err(import_error(
            path,
            format!(
                "format_version {} is not supported (this build reads {})",
                file.format_version, NARRATOR_FORMAT_VERSION
            ),
        ));
    }
    Ok(Some(file.narrators))
}

pub(super) fn write(path: &Path, narrators: &[Narrator]) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(&NarratorFileRef {
        format_version: NARRATOR_FORMAT_VERSION,
        narrators,
    })
    .map_err(|error| import_error(path, error))?;
    write_atomic(path, &bytes)
}

pub(super) fn valid_label(path: &Path, label: &str, description: &str) -> Result<String> {
    let label = label.trim();
    if label.is_empty() || label.chars().any(char::is_control) {
        return Err(import_error(path, format!("enter a valid {description}")));
    }
    Ok(label.to_owned())
}

pub(super) fn import_error(path: &Path, error: impl std::fmt::Display) -> AudioError {
    AudioError::Import {
        path: path.to_path_buf(),
        reason: error.to_string(),
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| import_error(path, "the narrator store has no parent directory"))?;
    fs::create_dir_all(parent).map_err(|error| import_error(path, error))?;
    let (temporary, mut file) =
        create_temporary(parent).map_err(|error| import_error(path, error))?;
    let result = (|| -> io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if let Err(error) = result {
        let mut reason = error.to_string();
        if let Err(cleanup) = fs::remove_file(&temporary)
            && cleanup.kind() != io::ErrorKind::NotFound
        {
            reason.push_str(&format!("; temporary-file cleanup failed: {cleanup}"));
        }
        return Err(import_error(path, reason));
    }
    Ok(())
}

fn create_temporary(parent: &Path) -> io::Result<(PathBuf, File)> {
    static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);
    for _ in 0..128 {
        let counter = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".narrators-{}-{counter}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "cannot create a unique narrator store temporary file",
    ))
}

#[cfg(test)]
#[path = "narrators_io_tests.rs"]
mod tests;
