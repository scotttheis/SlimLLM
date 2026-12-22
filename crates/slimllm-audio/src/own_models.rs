//! "Add my own model" (task 9.18, AUDIO_PLAN §3.11): a folder of the user's own speech model is
//! checked (safetensors weights, `config.json`, tokenizer files where the engine needs them, an
//! engine SlimLLM knows) and registered in `<data_dir>/audio_own_models.json`. PyTorch pickles
//! are refused with the conversion hint. Registering never copies, moves or changes the folder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::AudioError;

const FILE: &str = "audio_own_models.json";
const FORMAT_VERSION: u32 = 1;

/// A registered folder.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct OwnModel {
    pub id: String,
    pub name: String,
    pub engine: String,
    pub dir: PathBuf,
}

impl OwnModel {
    /// Total size of the files in the registered model folder.
    #[must_use]
    pub fn size_bytes(&self) -> u64 {
        walk(&self.dir, 2)
            .unwrap_or_default()
            .iter()
            .filter_map(|path| std::fs::metadata(path).ok())
            .map(|metadata| metadata.len())
            .sum()
    }
}

#[derive(Deserialize, Serialize)]
struct Stored {
    format_version: u32,
    models: Vec<OwnModel>,
}

/// The registered folders (an unreadable file counts as none, and is left alone).
#[must_use]
pub fn list(data_dir: &Path) -> Vec<OwnModel> {
    std::fs::read_to_string(data_dir.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Stored>(&text).ok())
        .map(|stored| stored.models)
        .unwrap_or_default()
}

fn store(data_dir: &Path, models: Vec<OwnModel>) -> Result<(), AudioError> {
    std::fs::create_dir_all(data_dir)?;
    let text = serde_json::to_string_pretty(&Stored {
        format_version: FORMAT_VERSION,
        models,
    })
    .map_err(|e| AudioError::Download(e.to_string()))?;
    let path = data_dir.join(FILE);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Checks `dir` and returns the engine it is for.
pub fn check_folder(dir: &Path) -> Result<String, AudioError> {
    let refuse = |reason: String| AudioError::Import {
        path: dir.to_path_buf(),
        reason,
    };
    if !dir.is_dir() {
        return Err(refuse("not a folder".into()));
    }
    let mut weights = false;
    for entry in walk(dir, 2)? {
        let ext = entry
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ext.as_str() {
            "pt" | "pth" | "bin" | "ckpt" => {
                return Err(refuse(format!(
                    "{} is a PyTorch file, which Audio never loads; convert it first with \
                     `slimllm audio convert` (or the audio_convert_models tool)",
                    entry.display()
                )));
            }
            "safetensors" => weights = true,
            _ => {}
        }
    }
    if !weights {
        return Err(refuse("no .safetensors weights in it".into()));
    }
    let config = std::fs::read_to_string(dir.join("config.json"))
        .map_err(|_| refuse("config.json is missing".into()))?;
    let config: serde_json::Value =
        serde_json::from_str(&config).map_err(|e| refuse(format!("config.json: {e}")))?;
    let engine = match config.get("model_type").and_then(|v| v.as_str()) {
        Some("qwen3_tts") => "qwen3-tts",
        Some("vibevoice") => "vibevoice",
        _ if config.get("istftnet").is_some() => "kokoro",
        Some(other) => return Err(refuse(format!("unknown model type '{other}'"))),
        None => {
            return Err(refuse(
                "config.json does not say which engine it is for".into(),
            ));
        }
    };
    if engine != "kokoro" && !dir.join("tokenizer.json").is_file() {
        return Err(refuse(format!(
            "tokenizer.json is missing ({engine} needs it next to config.json)"
        )));
    }
    Ok(engine.to_owned())
}

/// Checks `dir` and registers it under `name` (default: the folder name).
pub fn add(data_dir: &Path, dir: &Path, name: Option<&str>) -> Result<OwnModel, AudioError> {
    let engine = check_folder(dir)?;
    let name = name
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "My model".into());
    let id = format!("own-{}", slug(&name));
    let mut models = list(data_dir);
    if models.iter().any(|m| m.id == id || m.dir == dir) {
        return Err(AudioError::Import {
            path: dir.to_path_buf(),
            reason: format!("already added (as {id})"),
        });
    }
    let model = OwnModel {
        id,
        name,
        engine,
        dir: dir.to_path_buf(),
    };
    models.push(model.clone());
    store(data_dir, models)?;
    Ok(model)
}

/// Unregisters a folder (the folder itself is untouched). Returns whether it was registered.
pub fn remove(data_dir: &Path, id: &str) -> Result<bool, AudioError> {
    let mut models = list(data_dir);
    let before = models.len();
    models.retain(|m| m.id != id);
    if models.len() == before {
        return Ok(false);
    }
    store(data_dir, models)?;
    Ok(true)
}

fn slug(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-').to_owned();
    if slug.is_empty() {
        "model".into()
    } else {
        slug
    }
}

/// Files in `dir` and its subfolders, `depth` levels deep.
fn walk(dir: &Path, depth: usize) -> Result<Vec<PathBuf>, AudioError> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            if depth > 0 {
                out.extend(walk(&path, depth - 1)?);
            }
        } else {
            out.push(path);
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "own_models_tests.rs"]
mod tests;
