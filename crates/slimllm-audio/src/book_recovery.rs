//! Recovery journal for replacing an existing saved-book directory.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use crate::Result;
use crate::book::{BOOK_TRANSACTION_PREFIX as TRANSACTION_PREFIX, book_error, valid_book_name};

const JOURNAL_VERSION: u32 = 1;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SaveJournal {
    format_version: u32,
    target_name: String,
    manifest_sha256: String,
}

pub(crate) fn replace_folder(
    staging: TempDir,
    target: &Path,
    validate: impl Fn(&Path) -> Result<()>,
) -> Result<()> {
    let (backup, journal_path, target_name) = transaction_paths(target)?;
    if !exists(target)? {
        fs::rename(staging.path(), target).map_err(|error| book_error(target, error))?;
        return Ok(());
    }
    if exists(&backup)? || exists(&journal_path)? {
        return Err(book_error(
            target,
            "an unfinished book-save transaction must be recovered first",
        ));
    }
    let staged_manifest = staging.path().join("book.json");
    let manifest = read_regular_file(&staged_manifest)?;
    let journal = SaveJournal {
        format_version: JOURNAL_VERSION,
        target_name,
        manifest_sha256: hex::encode(Sha256::digest(&manifest)),
    };
    write_journal(&journal_path, &journal)?;

    if let Err(error) = fs::rename(target, &backup) {
        remove_journal(&journal_path)?;
        return Err(book_error(target, error));
    }
    if let Err(error) = fs::rename(staging.path(), target) {
        return match fs::rename(&backup, target) {
            Ok(()) => {
                remove_journal(&journal_path)?;
                Err(book_error(target, error))
            }
            Err(restore) => Err(book_error(
                target,
                format!(
                    "save failed: {error}; previous book could not be restored: {restore}; it remains at {}",
                    backup.display()
                ),
            )),
        };
    }

    verify_new_folder(target, &journal, &validate)?;
    fs::remove_dir_all(&backup).map_err(|error| book_error(&backup, error))?;
    remove_journal(&journal_path)
}

pub(crate) fn recover_folder(target: &Path, validate: impl Fn(&Path) -> Result<()>) -> Result<()> {
    let (backup, journal_path, target_name) = transaction_paths(target)?;
    let target_exists = exists(target)?;
    let backup_exists = exists(&backup)?;
    if !exists(&journal_path)? {
        return match (target_exists, backup_exists) {
            (false, true) => fs::rename(&backup, target).map_err(|error| book_error(target, error)),
            (true, true) => Ok(()),
            _ => Ok(()),
        };
    }

    let journal = read_journal(&journal_path)?;
    if journal.format_version != JOURNAL_VERSION
        || journal.target_name != target_name
        || !valid_hash(&journal.manifest_sha256)
    {
        return Err(book_error(
            &journal_path,
            "invalid book-save recovery journal",
        ));
    }
    match (target_exists, backup_exists) {
        (false, true) => {
            fs::rename(&backup, target).map_err(|error| book_error(target, error))?;
            remove_journal(&journal_path)
        }
        (true, true) => {
            verify_new_folder(target, &journal, &validate).map_err(|error| {
                book_error(
                    target,
                    format!(
                        "new book could not be verified; previous copy remains at {}: {error}",
                        backup.display()
                    ),
                )
            })?;
            fs::remove_dir_all(&backup).map_err(|error| book_error(&backup, error))?;
            remove_journal(&journal_path)
        }
        (true, false) => remove_journal(&journal_path),
        (false, false) => Err(book_error(
            target,
            "book-save journal exists but neither the target nor its backup is present",
        )),
    }
}

pub(crate) fn recover_pending_in(
    directory: &Path,
    validate: impl Fn(&Path) -> Result<()> + Copy,
) -> Result<()> {
    let directory = match fs::canonicalize(directory) {
        Ok(directory) => directory,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(book_error(directory, error)),
    };
    let entries = fs::read_dir(&directory).map_err(|error| book_error(&directory, error))?;
    let mut targets = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| book_error(&directory, error))?;
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if let Some(target_name) = name
            .strip_prefix(TRANSACTION_PREFIX)
            .and_then(|tail| tail.strip_suffix(".json"))
        {
            let journal = read_journal(&path)?;
            if journal.target_name != target_name || !valid_target_name(&journal.target_name) {
                return Err(book_error(
                    &path,
                    "journal filename does not match its target",
                ));
            }
            targets.push(directory.join(target_name));
        } else if let Some(target_name) = name
            .strip_prefix(TRANSACTION_PREFIX)
            .and_then(|tail| tail.strip_suffix(".backup"))
            && valid_target_name(target_name)
        {
            targets.push(directory.join(target_name));
        }
    }
    targets.sort();
    targets.dedup();
    for target in targets {
        recover_folder(&target, validate)?;
    }
    Ok(())
}

pub(crate) fn is_transaction_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(TRANSACTION_PREFIX))
}

fn verify_new_folder(
    target: &Path,
    journal: &SaveJournal,
    validate: &impl Fn(&Path) -> Result<()>,
) -> Result<()> {
    let manifest_path = target.join("book.json");
    let manifest = read_regular_file(&manifest_path)?;
    let actual = hex::encode(Sha256::digest(&manifest));
    if actual != journal.manifest_sha256 {
        return Err(book_error(&manifest_path, "new book manifest hash changed"));
    }
    validate(target)
}

fn read_journal(path: &Path) -> Result<SaveJournal> {
    let bytes = read_regular_file(path)?;
    serde_json::from_slice(&bytes).map_err(|error| book_error(path, error))
}

fn read_regular_file(path: &Path) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).map_err(|error| book_error(path, error))?;
    if !metadata.file_type().is_file() {
        return Err(book_error(path, "expected a regular transaction file"));
    }
    fs::read(path).map_err(|error| book_error(path, error))
}

fn write_journal(path: &Path, journal: &SaveJournal) -> Result<()> {
    let bytes = serde_json::to_vec(journal).map_err(|error| book_error(path, error))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| book_error(path, error))?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| book_error(path, error))
}

fn remove_journal(path: &Path) -> Result<()> {
    fs::remove_file(path).map_err(|error| book_error(path, error))
}

fn transaction_paths(target: &Path) -> Result<(PathBuf, PathBuf, String)> {
    let parent = target
        .parent()
        .ok_or_else(|| book_error(target, "target folder has no parent"))?;
    let target_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| valid_target_name(name))
        .ok_or_else(|| book_error(target, "target folder name cannot be used for recovery"))?;
    let prefix = format!("{TRANSACTION_PREFIX}{target_name}");
    Ok((
        parent.join(format!("{prefix}.backup")),
        parent.join(format!("{prefix}.json")),
        target_name.to_owned(),
    ))
}

fn valid_target_name(name: &str) -> bool {
    valid_book_name(name)
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(book_error(path, error)),
    }
}
