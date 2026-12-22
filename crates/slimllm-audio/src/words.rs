//! Ordered text replacement rules and named JSON lists for Audio.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::{AudioError, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordRule {
    pub find: String,
    pub replace: String,
    pub whole_word: bool,
    pub match_case: bool,
}

/// Apply rules in order, returning only final changes at their original indices.
/// Case-insensitive matching compares Unicode lowercase mappings of characters.
#[must_use]
pub fn apply_rules(lines: &[String], rules: &[WordRule]) -> Vec<Option<String>> {
    lines
        .iter()
        .map(|line| {
            let mut replaced = line.clone();
            for rule in rules {
                if !rule.find.is_empty() {
                    replaced = replace_line(&replaced, rule);
                }
            }
            (replaced != *line).then_some(replaced)
        })
        .collect()
}

fn replace_line(text: &str, rule: &WordRule) -> String {
    let (search, boundaries) = search_text(text, rule.match_case);
    let needle = if rule.match_case {
        rule.find.clone()
    } else {
        rule.find.chars().flat_map(char::to_lowercase).collect()
    };
    let mut output = String::new();
    let mut copied = 0;
    for &(search_start, start) in &boundaries {
        if start < copied || !search[search_start..].starts_with(&needle) {
            continue;
        }
        let search_end = search_start + needle.len();
        let Ok(end_index) = boundaries.binary_search_by_key(&search_end, |&(offset, _)| offset)
        else {
            // A match may not consume only part of an expanded lowercase character.
            continue;
        };
        let end = boundaries[end_index].1;
        if rule.whole_word
            && (text[..start].chars().next_back().is_some_and(is_word)
                || text[end..].chars().next().is_some_and(is_word))
        {
            continue;
        }
        output.push_str(&text[copied..start]);
        output.push_str(&rule.replace);
        copied = end;
    }
    output.push_str(&text[copied..]);
    output
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn search_text(text: &str, match_case: bool) -> (String, Vec<(usize, usize)>) {
    let mut search = String::with_capacity(text.len());
    let mut boundaries = Vec::new();
    for (original_offset, character) in text.char_indices() {
        boundaries.push((search.len(), original_offset));
        if match_case {
            search.push(character);
        } else {
            search.extend(character.to_lowercase());
        }
    }
    boundaries.push((search.len(), text.len()));
    (search, boundaries)
}

/// Save a JSON list by replacing its destination with a complete temporary file.
pub fn save_list(data_dir: &Path, name: &str, rules: &[WordRule]) -> Result<()> {
    let path = list_path(data_dir, name)?;
    let directory = list_directory(data_dir);
    let bytes = serde_json::to_vec_pretty(rules).map_err(|error| import_error(&path, error))?;
    fs::create_dir_all(&directory).map_err(|error| import_error(&path, error))?;
    let (temporary, mut file) =
        create_temporary(&directory).map_err(|error| import_error(&path, error))?;
    // The closure owns the handle, so it is closed before cleanup on every error path.
    let result = (|| -> io::Result<()> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &path)
    })();
    if let Err(error) = result {
        let mut reason = error.to_string();
        if let Err(cleanup) = fs::remove_file(&temporary)
            && cleanup.kind() != io::ErrorKind::NotFound
        {
            reason.push_str(&format!("; temporary-file cleanup failed: {cleanup}"));
        }
        return Err(import_error(&path, reason));
    }
    Ok(())
}

/// Read a named JSON list, retaining its path in filesystem and JSON errors.
pub fn load_list(data_dir: &Path, name: &str) -> Result<Vec<WordRule>> {
    let path = list_path(data_dir, name)?;
    let bytes = fs::read(&path).map_err(|error| import_error(&path, error))?;
    serde_json::from_slice(&bytes).map_err(|error| import_error(&path, error))
}

/// List JSON file stems in sorted order; an absent directory has no lists.
pub fn list_names(data_dir: &Path) -> Result<Vec<String>> {
    let directory = list_directory(data_dir);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(import_error(&directory, error)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| import_error(&directory, error))?;
        let path = entry.path();
        if !entry
            .file_type()
            .map_err(|error| import_error(&path, error))?
            .is_file()
            || path.extension().is_none_or(|extension| extension != "json")
        {
            continue;
        }
        if let Some(name) = path.file_stem().and_then(|stem| stem.to_str())
            && valid_name(name)
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

fn list_directory(data_dir: &Path) -> PathBuf {
    data_dir.join("audio").join("word_lists")
}

fn list_path(data_dir: &Path, name: &str) -> Result<PathBuf> {
    let directory = list_directory(data_dir);
    if !valid_name(name) {
        return Err(import_error(
            &directory,
            format!("invalid word-list name: {name:?}"),
        ));
    }
    Ok(directory.join(format!("{name}.json")))
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.contains("..")
        && !name.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'
                )
        })
        && !name.ends_with(['.', ' '])
        && matches!(
            Path::new(name).components().next(),
            Some(Component::Normal(_))
        )
}

fn create_temporary(directory: &Path) -> io::Result<(PathBuf, File)> {
    static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);
    for _ in 0..128 {
        let counter = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(".word-list-{}-{counter}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "cannot create a unique word-list temporary file",
    ))
}

fn import_error(path: &Path, error: impl std::fmt::Display) -> AudioError {
    AudioError::Import {
        path: path.to_path_buf(),
        reason: error.to_string(),
    }
}
