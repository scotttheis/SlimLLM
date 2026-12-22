//! A searchable index of a folder's text files (Phase 12): files are split into overlapping
//! chunks, each chunk gets an embedding, and the index is a versioned JSON file in
//! `<data_dir>/embeddings/<name>.json`. Search embeds the question and ranks chunks by cosine
//! similarity. The folder is only read, never changed.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::embeddings::{EmbedClient, cosine};
use crate::{Error, Result};

pub const FORMAT_VERSION: u32 = 1;
/// Characters per chunk and the overlap between neighbours.
pub const CHUNK_CHARS: usize = 1200;
pub const OVERLAP_CHARS: usize = 200;
/// Files larger than this are skipped (not notes).
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// File types that are read.
pub const TEXT_EXTENSIONS: [&str; 6] = ["txt", "md", "markdown", "rst", "org", "csv"];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Chunk {
    /// Path relative to the indexed folder, with `/`.
    pub file: String,
    /// Character offset of the chunk in the file.
    pub start: usize,
    pub text: String,
    pub vector: Vec<f32>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Index {
    pub format_version: u32,
    pub name: String,
    pub model: String,
    pub folder: PathBuf,
    pub files: usize,
    pub skipped: Vec<String>,
    pub chunks: Vec<Chunk>,
}

/// One search result.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Hit {
    pub file: String,
    pub start: usize,
    pub score: f32,
    pub text: String,
}

/// Where indexes live.
#[must_use]
pub fn store_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("embeddings")
}

/// Index names are file-name safe: 1-64 of `A-Z a-z 0-9 . _ -`, not starting with a dot.
pub fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(Error::Message(format!(
            "index name '{name}': use 1-64 letters, digits, '.', '_' or '-'"
        )))
    }
}

/// Splits `text` into chunks of about [`CHUNK_CHARS`], preferring paragraph and sentence ends,
/// with [`OVERLAP_CHARS`] shared between neighbours. Returns `(char offset, chunk)`.
#[must_use]
pub fn chunk_text(text: &str) -> Vec<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let hard_end = (start + CHUNK_CHARS).min(chars.len());
        let mut end = hard_end;
        if hard_end < chars.len() {
            let window = &chars[start..hard_end];
            let min = window.len() / 2;
            let cut = find_break(window, min, "\n\n")
                .or_else(|| find_break(window, min, ". "))
                .or_else(|| find_break(window, min, " "));
            if let Some(cut) = cut {
                end = start + cut;
            }
        }
        let chunk: String = chars[start..end].iter().collect();
        if !chunk.trim().is_empty() {
            out.push((start, chunk.trim().to_owned()));
        }
        if end >= chars.len() {
            break;
        }
        start = end.saturating_sub(OVERLAP_CHARS).max(start + 1);
    }
    out
}

/// The last place in `window` (after `min`) just past `marker`.
fn find_break(window: &[char], min: usize, marker: &str) -> Option<usize> {
    let marker: Vec<char> = marker.chars().collect();
    (min..=window.len().saturating_sub(marker.len()))
        .rev()
        .find(|&i| window[i..i + marker.len()] == marker[..])
        .map(|i| i + marker.len())
}

/// Text files under `folder` (subfolders included, hidden ones skipped), sorted. Returns
/// `(files, skipped with a reason)`.
pub fn collect_files(folder: &Path) -> Result<(Vec<PathBuf>, Vec<String>)> {
    if !folder.is_dir() {
        return Err(Error::Message(format!(
            "'{}' is not a folder",
            folder.display()
        )));
    }
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    // Links are followed, but each real folder is read once, so a link back up the tree
    // cannot repeat every file.
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if !seen.insert(std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone())) {
            continue;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if dir.as_path() == folder => return Err(error.into()),
            // One unreadable subfolder must not sink the whole index.
            Err(error) => {
                skipped.push(format!("{} (cannot read: {error})", relative(folder, &dir)));
                continue;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let hidden = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'));
            if hidden {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if !TEXT_EXTENSIONS.contains(&ext.as_str()) {
                continue;
            }
            let size = path.metadata().map(|m| m.len()).unwrap_or(0);
            if size > MAX_FILE_BYTES {
                skipped.push(format!("{} (larger than 2 MB)", relative(folder, &path)));
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok((files, skipped))
}

fn relative(folder: &Path, path: &Path) -> String {
    path.strip_prefix(folder)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Reads, chunks and embeds `folder`, then saves the index as `name`.
pub async fn build(
    client: &EmbedClient,
    model: &str,
    folder: &Path,
    name: &str,
    data_dir: &Path,
) -> Result<Index> {
    check_name(name)?;
    let (files, mut skipped) = collect_files(folder)?;
    // An index's passages are shown by search, so SlimLLM's keys and tokens never go in.
    let secrets = crate::secret::SecretFiles::new(data_dir, None);
    let mut chunks = Vec::new();
    let mut read = 0;
    for path in &files {
        if secrets.contains(path) {
            skipped.push(format!(
                "{} (SlimLLM secret file, never indexed)",
                relative(folder, path)
            ));
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            skipped.push(format!("{} (not UTF-8 text)", relative(folder, path)));
            continue;
        };
        read += 1;
        for (start, text) in chunk_text(&text) {
            chunks.push(Chunk {
                file: relative(folder, path),
                start,
                text,
                vector: Vec::new(),
            });
        }
    }
    let texts: Vec<String> = chunks.iter().map(|c| c.text.clone()).collect();
    let vectors = client.embed(model, &texts).await?;
    for (chunk, vector) in chunks.iter_mut().zip(vectors) {
        chunk.vector = vector;
    }
    let index = Index {
        format_version: FORMAT_VERSION,
        name: name.to_owned(),
        model: model.to_owned(),
        folder: folder.to_path_buf(),
        files: read,
        skipped,
        chunks,
    };
    save(data_dir, &index)?;
    Ok(index)
}

/// The best `top_k` chunks for a question vector.
#[must_use]
pub fn search(index: &Index, query: &[f32], top_k: usize) -> Vec<Hit> {
    let mut hits: Vec<Hit> = index
        .chunks
        .iter()
        .map(|c| Hit {
            file: c.file.clone(),
            start: c.start,
            score: cosine(&c.vector, query),
            text: c.text.clone(),
        })
        .collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits.truncate(top_k);
    hits
}

pub fn save(data_dir: &Path, index: &Index) -> Result<()> {
    check_name(&index.name)?;
    let dir = store_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.json", index.name));
    let tmp = dir.join(format!("{}.json.tmp", index.name));
    let text = serde_json::to_string(index)
        .map_err(|error| Error::Message(format!("cannot write the index: {error}")))?;
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn load(data_dir: &Path, name: &str) -> Result<Index> {
    check_name(name)?;
    let path = store_dir(data_dir).join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path)
        .map_err(|_| Error::Message(format!("no index named '{name}' (see list_indexes)")))?;
    let index: Index = serde_json::from_str(&text)
        .map_err(|error| Error::Message(format!("index '{name}' is damaged: {error}")))?;
    if index.format_version != FORMAT_VERSION {
        return Err(Error::Message(format!(
            "index '{name}' has format {}; rebuild it with index_folder",
            index.format_version
        )));
    }
    Ok(index)
}

/// `(name, model, folder, chunks)` of every index, sorted by name.
#[must_use]
pub fn list(data_dir: &Path) -> Vec<(String, String, PathBuf, usize)> {
    let Ok(entries) = std::fs::read_dir(store_dir(data_dir)) else {
        return Vec::new();
    };
    let mut out: Vec<_> = entries
        .filter_map(std::result::Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_str()?.strip_suffix(".json")?.to_owned();
            let index = load(data_dir, &name).ok()?;
            Some((name, index.model, index.folder, index.chunks.len()))
        })
        .collect();
    out.sort();
    out
}

/// Deletes an index file (never the indexed folder). Returns whether it existed.
pub fn delete(data_dir: &Path, name: &str) -> Result<bool> {
    check_name(name)?;
    match std::fs::remove_file(store_dir(data_dir).join(format!("{name}.json"))) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
#[path = "embed_index_tests.rs"]
mod tests;
