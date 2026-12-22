//! The list of speech models (`audio_models.toml`) and the rule that pickle files are never
//! loaded at run time (the design notes §3.3).

use std::collections::HashSet;
use std::path::{Component, Path};

use serde::Deserialize;

use crate::error::{AudioError, Result};

/// The list shipped with this build.
const BUILT_IN: &str = include_str!("../audio_models.toml");
const SUPPORTED_FORMAT: u32 = 1;
/// Engines this build knows how to run (or will, in task 9.5).
const KNOWN_ENGINES: [&str; 7] = [
    "kokoro",
    "qwen3-tts",
    "qwen3-tts-clone",
    "vibevoice",
    "indextts2",
    "omnivoice",
    "voxtral",
];

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format_version: u32,
    #[serde(rename = "model", default)]
    pub models: Vec<ModelSpec>,
    #[serde(rename = "voice_set", default)]
    pub voice_sets: Vec<VoiceSetSpec>,
}

/// Where a download-only entry gets its file list from (task 9.18).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FilesFrom {
    Huggingface,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ModelStatus {
    Installed,
    Download,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSpec {
    pub id: String,
    pub name: String,
    /// The short name the pickers show (for example "Qwen 1.7B · Clone"); empty = `name`.
    #[serde(default)]
    pub short: String,
    pub engine: String,
    /// Folder under `[audio] models_dir`.
    pub dir: String,
    #[serde(default)]
    pub default: bool,
    pub source: String,
    #[serde(default)]
    pub source_revision: String,
    pub licence: String,
    #[serde(default)]
    pub licence_note: String,
    #[serde(default)]
    pub gated: bool,
    pub status: ModelStatus,
    #[serde(default)]
    pub speed_note: String,
    #[serde(default)]
    pub vram_note: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub size_bytes: u64,
    /// Set on download-only entries, whose `files` list is empty until 9.18 fills it in.
    #[serde(default)]
    pub files_from: Option<FilesFrom>,
    #[serde(default)]
    pub files: Vec<FileSpec>,
}

/// Rough GPU-memory estimates already used by Audio's load warning, in MiB.
pub(crate) fn approximate_vram_mib(engine: &str) -> Option<u64> {
    match engine {
        "kokoro" => Some(2_000),
        "qwen3-tts" | "qwen3-tts-clone" => Some(5_500),
        "vibevoice" => Some(12_500),
        "indextts2" => Some(5_400),
        _ => None,
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceSetSpec {
    pub id: String,
    pub name: String,
    pub dir: String,
    pub source: String,
    pub licence: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub files: Vec<FileSpec>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FileSpec {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    /// Where the downloader fetches it when not from the model's own repository (for example
    /// a tokenizer from the base model). Default: `<source>/resolve/<source_revision>/<path>`.
    #[serde(default)]
    pub url: Option<String>,
    /// A PyTorch pickle: converted once, never loaded.
    #[serde(default)]
    pub convert: bool,
}

impl Manifest {
    /// The list built into this program.
    pub fn built_in() -> Result<Self> {
        Self::parse(BUILT_IN)
    }

    /// Parses and checks a model list.
    pub fn parse(text: &str) -> Result<Self> {
        let manifest: Self =
            toml::from_str(text).map_err(|error| AudioError::Manifest(error.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    #[must_use]
    pub fn model(&self, id: &str) -> Option<&ModelSpec> {
        self.models.iter().find(|model| model.id == id)
    }

    /// The model the picker marks "(default)".
    #[must_use]
    pub fn default_model(&self) -> Option<&ModelSpec> {
        self.models.iter().find(|model| model.default)
    }

    fn validate(&self) -> Result<()> {
        let bad = |message: String| Err(AudioError::Manifest(message));
        if self.format_version != SUPPORTED_FORMAT {
            return bad(format!(
                "format_version {} is not supported (this build reads {SUPPORTED_FORMAT})",
                self.format_version
            ));
        }
        if self.models.iter().filter(|model| model.default).count() != 1 {
            return bad("exactly one model must have default = true".into());
        }
        let mut ids = HashSet::new();
        for model in &self.models {
            if !ids.insert(model.id.as_str()) {
                return bad(format!("model id '{}' is used twice", model.id));
            }
            if !KNOWN_ENGINES.contains(&model.engine.as_str()) {
                return bad(format!(
                    "model '{}' names an unknown engine '{}'",
                    model.id, model.engine
                ));
            }
            check_relative(&model.id, &model.dir)?;
            if model.files.is_empty() && model.files_from.is_none() {
                return bad(format!(
                    "model '{}' has no files and no files_from, so nothing could be installed",
                    model.id
                ));
            }
            if model.status == ModelStatus::Installed && model.files.is_empty() {
                return bad(format!(
                    "model '{}' is installed but lists no files",
                    model.id
                ));
            }
            check_files(&model.id, &model.files)?;
        }
        for set in &self.voice_sets {
            if !ids.insert(set.id.as_str()) {
                return bad(format!("id '{}' is used twice", set.id));
            }
            check_relative(&set.id, &set.dir)?;
            check_files(&set.id, &set.files)?;
        }
        Ok(())
    }
}

impl ModelSpec {
    /// Files an engine loads at run time (everything except pickles awaiting conversion).
    pub fn runtime_files(&self) -> impl Iterator<Item = &FileSpec> {
        self.files.iter().filter(|file| !file.convert)
    }

    /// Files under `models_dir` that are missing or have the wrong size. Cheap (no hashing);
    /// the doctor (9.16) checks hashes.
    #[must_use]
    pub fn missing_files(&self, models_dir: &Path) -> Vec<String> {
        self.missing_files_in(&models_dir.join(&self.dir))
    }

    /// Like [`Self::missing_files`], for a model folder that is already known.
    #[must_use]
    pub fn missing_files_in(&self, root: &Path) -> Vec<String> {
        self.files
            .iter()
            .filter(|file| {
                std::fs::metadata(root.join(&file.path))
                    .map_or(true, |meta| meta.len() != file.bytes)
            })
            .map(|file| file.path.clone())
            .collect()
    }
}

/// A manifest path must stay inside the folder it is joined to.
fn check_relative(owner: &str, path: &str) -> Result<()> {
    let ok = !path.is_empty()
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if ok {
        Ok(())
    } else {
        Err(AudioError::Manifest(format!(
            "'{owner}': path '{path}' must be a relative path without '..'"
        )))
    }
}

fn check_files(owner: &str, files: &[FileSpec]) -> Result<()> {
    let mut seen = HashSet::new();
    for file in files {
        check_relative(owner, &file.path)?;
        if !seen.insert(file.path.as_str()) {
            return Err(AudioError::Manifest(format!(
                "'{owner}': file '{}' is listed twice",
                file.path
            )));
        }
        let hash_ok = file.sha256.len() == 64
            && file
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if !hash_ok {
            return Err(AudioError::Manifest(format!(
                "'{owner}': file '{}' has a bad sha256 (64 lowercase hex characters expected)",
                file.path
            )));
        }
        let pickle = kind_of(Path::new(&file.path)) == FileKind::Pickle;
        if pickle != file.convert {
            return Err(AudioError::Manifest(format!(
                "'{owner}': file '{}' {}",
                file.path,
                if pickle {
                    "is a pickle and must have convert = true"
                } else {
                    "has convert = true but is not a pickle file"
                }
            )));
        }
    }
    Ok(())
}

/// What a file is, judged by its name only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// `.safetensors`, `.json`, `.txt`: loadable at run time.
    Loadable,
    /// `.pt`, `.pth`, `.bin`, `.ckpt`: PyTorch pickle, refused.
    Pickle,
    Other,
}

#[must_use]
pub fn kind_of(path: &Path) -> FileKind {
    let extension = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase());
    match extension.as_deref() {
        Some("safetensors" | "json" | "txt") => FileKind::Loadable,
        Some("pt" | "pth" | "bin" | "ckpt") => FileKind::Pickle,
        _ => FileKind::Other,
    }
}

/// The gate every engine calls before opening a model file. Pickle files are refused with the
/// instruction to convert them; other unknown kinds are refused too.
pub fn ensure_loadable(path: &Path) -> Result<()> {
    match kind_of(path) {
        FileKind::Loadable => Ok(()),
        FileKind::Pickle => Err(AudioError::PickleRefused {
            path: path.to_path_buf(),
        }),
        FileKind::Other => Err(AudioError::UnsupportedFile {
            path: path.to_path_buf(),
        }),
    }
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
