//! Model listing: from a running router (`GET /models`) or, when it is not running, from
//! the GGUF files in `models_dir`. Only the first header key (`general.architecture`) is
//! read, to leave out image models that share the folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::{Error, Result};

#[path = "models_router.rs"]
mod router;
pub use router::{RouterClient, parse_router_models};

/// One model as `slimllm models` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModelEntry {
    /// The id clients put in `"model"`: file name without `.gguf`, or the folder name.
    pub id: String,
    /// Router status (`unloaded`, `loading`, `loaded`, `sleeping`); `None` when the engine
    /// is not running.
    pub status: Option<String>,
    pub size_bytes: Option<u64>,
}

/// Lists models the router would offer from `models_dir`, sorted by id. Mirrors the
/// b12069 layout: top-level `*.gguf` files, plus one model per subfolder holding a single
/// model (with its `mmproj` or split parts). Split files after `-00001-of-` are counted, not
/// listed. Image models and folders holding several models are not listed as models.
pub fn scan_models_dir(models_dir: &Path) -> Result<Vec<ModelEntry>> {
    let entries = fs::read_dir(models_dir).map_err(|error| {
        Error::Message(format!(
            "cannot read models folder '{}': {error}",
            models_dir.display()
        ))
    })?;
    let mut files: Vec<(String, u64)> = Vec::new();
    let mut models = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            // Only a folder holding exactly one chat model is a model; the models inside a
            // folder of several are listed one by one below (`nested_models`).
            let main = folder_models(&path);
            if let [only] = main.as_slice()
                && is_chat_model_file(only)
            {
                let size: u64 = gguf_files(&path).iter().map(|(_, size)| size).sum();
                models.push(ModelEntry {
                    id: name,
                    status: None,
                    size_bytes: Some(size),
                });
            }
        } else if let Some(stem) = gguf_stem(&name)
            && is_chat_model_file(&path)
        {
            files.push((stem.to_owned(), entry.metadata().map_or(0, |m| m.len())));
        }
    }
    for (stem, size) in &files {
        match split_part(stem) {
            Some((_, part)) if part != "00001" => continue,
            Some((prefix, _)) => {
                let total = files
                    .iter()
                    .filter(|(other, _)| split_part(other).is_some_and(|(p, _)| p == prefix))
                    .map(|(_, size)| size)
                    .sum();
                models.push(ModelEntry {
                    id: stem.clone(),
                    status: None,
                    size_bytes: Some(total),
                });
            }
            None => models.push(ModelEntry {
                id: stem.clone(),
                status: None,
                size_bytes: Some(*size),
            }),
        }
    }
    for found in nested_models(models_dir) {
        if !models.iter().any(|m| m.id == found.id) {
            models.push(ModelEntry {
                id: found.id,
                status: None,
                size_bytes: Some(found.size_bytes),
            });
        }
    }
    models.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(models)
}

/// Every chat model the app can use: the models folder (`scan_models_dir`, a missing folder
/// counts as empty) plus the Chat files in the places registry, sorted by id. A registered
/// file whose id the models folder already offers is not listed twice.
#[must_use]
pub fn chat_models(paths: &crate::paths::AppPaths) -> Vec<ModelEntry> {
    let mut models = scan_models_dir(paths.models_dir()).unwrap_or_default();
    let places = crate::models::places::Places::load(paths.data_dir());
    for file in places.chat_files() {
        let Some(stem) = file
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(gguf_stem)
        else {
            continue;
        };
        if models.iter().any(|m| m.id == stem) {
            continue;
        }
        models.push(ModelEntry {
            id: stem.to_owned(),
            status: None,
            size_bytes: fs::metadata(&file).ok().map(|m| m.len()),
        });
    }
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models
}

/// Finds a model file by name (case-insensitive) in the models folder, subfolders included.
/// Returns the id the engine knows it by and the path: the folder's name for a direct
/// subfolder holding one model (as `scan_models_dir` lists it), else the file stem.
#[must_use]
pub fn find_model_file(models_dir: &Path, file_name: &str) -> Option<(String, PathBuf)> {
    find_model_file_where(models_dir, file_name, |_| true)
}

/// As [`find_model_file`], taking the first file of that name that `accept` agrees to: two
/// folders can hold different builds under one name.
#[must_use]
pub fn find_model_file_where(
    models_dir: &Path,
    file_name: &str,
    accept: impl Fn(&Path) -> bool,
) -> Option<(String, PathBuf)> {
    let mut hits = Vec::new();
    find_walk(models_dir, file_name, 0, &mut hits);
    hits.sort_by(|a, b| a.1.cmp(&b.1));
    let (depth, path) = hits.into_iter().find(|(_, path)| accept(path))?;
    let stem = gguf_stem(path.file_name()?.to_str()?)?.to_owned();
    let parent = path.parent()?;
    let id = match parent.file_name().and_then(|n| n.to_str()) {
        Some(folder) if depth == 1 && folder_models(parent).len() == 1 => folder.to_owned(),
        _ => stem,
    };
    Some((id, path))
}

fn find_walk(dir: &Path, name: &str, depth: usize, hits: &mut Vec<(usize, PathBuf)>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            find_walk(&path, name, depth + 1, hits);
        } else if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(name)
        {
            hits.push((depth, path));
        }
    }
}

/// How many folder levels below the models folder are searched.
const MAX_SCAN_DEPTH: usize = 12;

/// A model file found deeper in the models folder than llama-server looks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NestedModel {
    pub id: String,
    /// The file to load (for a split model, its first part).
    pub path: PathBuf,
    pub size_bytes: u64,
}

/// Finds GGUF models in subfolders that llama-server's `--models-dir` does not offer on its
/// own. It lists a direct subfolder holding exactly one model as that one model, so those are
/// skipped; every model deeper down, or in a subfolder holding several models, is returned
/// (sorted by path; the first of two equal ids wins). Multimodal projector files
/// (`mmproj*`) and later split parts are not models.
#[must_use]
pub fn nested_models(models_dir: &Path) -> Vec<NestedModel> {
    let mut found = Vec::new();
    walk(models_dir, 0, &mut found);
    found.sort_by(|a, b| a.path.cmp(&b.path));
    let mut seen = std::collections::HashSet::new();
    found.retain(|m| seen.insert(m.id.clone()));
    found
}

fn walk(dir: &Path, depth: usize, found: &mut Vec<NestedModel>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let mut files: Vec<(String, PathBuf, u64)> = Vec::new();
    let mut subdirs = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // `metadata` follows links, so a link to a folder is searched too; the depth limit
        // ends any loop.
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            subdirs.push(path);
        } else if let Some(stem) = gguf_stem(&name)
            && !name.to_ascii_lowercase().contains("mmproj")
        {
            files.push((stem.to_owned(), path, meta.len()));
        }
    }
    let mut models: Vec<NestedModel> = Vec::new();
    for (stem, path, size) in &files {
        match split_part(stem) {
            Some((_, part)) if part != "00001" => {}
            Some((prefix, _)) => {
                let total = files
                    .iter()
                    .filter(|(o, _, _)| split_part(o).is_some_and(|(p, _)| p == prefix))
                    .map(|(_, _, size)| size)
                    .sum();
                models.push(NestedModel {
                    id: stem.clone(),
                    path: path.clone(),
                    size_bytes: total,
                });
            }
            None => models.push(NestedModel {
                id: stem.clone(),
                path: path.clone(),
                size_bytes: *size,
            }),
        }
    }
    // llama-server offers the top-level files itself, and a direct subfolder with a single
    // model as one model named after the folder.
    let offered_by_engine = depth == 0 || (depth == 1 && models.len() <= 1);
    if !offered_by_engine {
        found.extend(models.into_iter().filter(|m| is_chat_model_file(&m.path)));
    }
    for sub in subdirs {
        walk(&sub, depth + 1, found);
    }
}

pub(crate) fn gguf_stem(name: &str) -> Option<&str> {
    let dot = name.len().checked_sub(5)?;
    name.get(dot..)
        .filter(|ext| ext.eq_ignore_ascii_case(".gguf"))
        .and_then(|_| name.get(..dot))
}

/// The model files in one folder (not searching deeper): GGUF files that are neither
/// multimodal projectors (`mmproj*`) nor later split parts.
fn folder_models(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stem = gguf_stem(&name)?;
            let later_part = split_part(stem).is_some_and(|(_, part)| part != "00001");
            (!later_part && !name.to_ascii_lowercase().contains("mmproj")).then(|| entry.path())
        })
        .collect()
}

/// GGUF `general.architecture` values of image models and vision encoders. They can be in
/// the models folder (shared with image tools) but cannot chat, so they are not listed.
const NOT_CHAT_ARCHITECTURES: &[&str] = &[
    "flux",
    "chroma",
    "sd1",
    "sdxl",
    "sd3",
    "aura",
    "hidream",
    "cosmos",
    "ltxv",
    "hyvid",
    "wan",
    "lumina2",
    "qwen_image",
    "qwen_image21",
    "clip",
];

/// False for a GGUF file whose header names an image or vision-encoder architecture.
/// Anything unreadable counts as a chat model, so nothing is hidden by mistake.
#[must_use]
pub fn is_chat_model_file(path: &Path) -> bool {
    gguf_architecture(path).is_none_or(|arch| !NOT_CHAT_ARCHITECTURES.contains(&arch.as_str()))
}

/// The `general.architecture` value, which GGUF writers put first in the header.
fn gguf_architecture(path: &Path) -> Option<String> {
    use std::io::Read;
    fn string(file: &mut impl Read, max: u64) -> Option<String> {
        let mut len = [0u8; 8];
        file.read_exact(&mut len).ok()?;
        let len = u64::from_le_bytes(len);
        if len > max {
            return None;
        }
        let mut buf = vec![0; usize::try_from(len).ok()?];
        file.read_exact(&mut buf).ok()?;
        String::from_utf8(buf).ok()
    }
    let mut file = fs::File::open(path).ok()?;
    // Magic, version (u32), tensor count and key count (u64 each).
    let mut head = [0u8; 24];
    file.read_exact(&mut head).ok()?;
    if &head[..4] != b"GGUF" || string(&mut file, 64)? != "general.architecture" {
        return None;
    }
    let mut kind = [0u8; 4];
    file.read_exact(&mut kind).ok()?;
    // 8 = string.
    (u32::from_le_bytes(kind) == 8).then_some(())?;
    string(&mut file, 256)
}

/// False for a router entry that is not a chat model: an image model, or a folder holding
/// several models, which llama-server offers as one model named after the folder (checked
/// with b12069: it loads one arbitrary file of the folder).
fn router_entry_is_chat(model: &Value) -> bool {
    let Some(args) = model.pointer("/status/args").and_then(Value::as_array) else {
        return true;
    };
    let Some(file) = args
        .iter()
        .skip_while(|arg| arg.as_str() != Some("--model"))
        .nth(1)
        .and_then(Value::as_str)
    else {
        return true;
    };
    let file = Path::new(file);
    if !is_chat_model_file(file) {
        return false;
    }
    let id = model.get("id").and_then(Value::as_str);
    // Not arbitrary after all: the folder's picture model (the only entry that can see
    // pictures), or a file named after its folder.
    let named = file
        .file_name()
        .and_then(|name| gguf_stem(name.to_str()?))
        .zip(id)
        .is_some_and(|(stem, id)| stem.eq_ignore_ascii_case(id));
    let sees = args.iter().any(|arg| arg.as_str() == Some("--mmproj"));
    match file.parent() {
        Some(dir) if dir.file_name().and_then(|name| name.to_str()) == id => {
            named || sees || folder_models(dir).len() <= 1
        }
        _ => true,
    }
}

fn gguf_files(dir: &Path) -> Vec<(String, u64)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            gguf_stem(&name)?;
            Some((name, entry.metadata().ok()?.len()))
        })
        .collect()
}

/// `("name", "00002")` for a stem like `name-00002-of-00006`.
pub(crate) fn split_part(stem: &str) -> Option<(&str, &str)> {
    let (head, total) = stem.rsplit_once("-of-")?;
    let (prefix, part) = head.rsplit_once('-')?;
    let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (is_number(part) && is_number(total)).then_some((prefix, part))
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
