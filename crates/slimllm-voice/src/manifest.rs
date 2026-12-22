//! The list of voice models (`voice_models.toml`), the hash check, and the rule that pickle files
//! are never loaded (the design notes §3 Safety; the project plan Rule 16).

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use slimllm_core::models::Kind;
use slimllm_core::models::places::Places;

use crate::error::{Result, VoiceError};

pub use crate::bundled::bundled_file;

/// The list shipped with this build.
const BUILT_IN: &str = include_str!("../voice_models.toml");
const SUPPORTED_FORMAT: u32 = 1;
/// The only file types Voice loads. Pickle formats (`.pt`, `.pth`, `.bin`, `.ckpt`, `.pkl`) can
/// run code when opened and are refused.
const ALLOWED_EXTENSIONS: [&str; 3] = ["safetensors", "onnx", "json"];
const HASH_CHUNK: usize = 64 * 1024;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format_version: u32,
    #[serde(rename = "model", default)]
    pub models: Vec<ModelSpec>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSpec {
    pub id: String,
    pub name: String,
    /// Folder under `[voice] models_dir`.
    pub dir: String,
    /// `tts`, `tts-cloning`, `stt` or `vad`.
    pub role: String,
    pub source: String,
    #[serde(default)]
    pub source_revision: String,
    pub licence: String,
    #[serde(default)]
    pub licence_note: String,
    #[serde(default)]
    pub gated: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub files: Vec<FileSpec>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FileSpec {
    pub path: String,
    pub bytes: u64,
    /// Empty only for a gated file whose hash is not pinned yet.
    pub sha256: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub source_in_repo: String,
}

const KNOWN_ROLES: [&str; 4] = ["tts", "tts-cloning", "stt", "vad"];

impl Manifest {
    pub fn built_in() -> Result<Self> {
        Self::parse(BUILT_IN)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let manifest: Self =
            toml::from_str(text).map_err(|error| VoiceError::Manifest(error.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    #[must_use]
    pub fn model(&self, id: &str) -> Option<&ModelSpec> {
        self.models.iter().find(|model| model.id == id)
    }

    fn validate(&self) -> Result<()> {
        let bad = |message: String| Err(VoiceError::Manifest(message));
        if self.format_version != SUPPORTED_FORMAT {
            return bad(format!(
                "format_version {} is not supported (this build reads {SUPPORTED_FORMAT})",
                self.format_version
            ));
        }
        let mut ids = HashSet::new();
        for model in &self.models {
            if !ids.insert(model.id.as_str()) {
                return bad(format!("model id '{}' is used twice", model.id));
            }
            if !KNOWN_ROLES.contains(&model.role.as_str()) {
                return bad(format!(
                    "model '{}' has unknown role '{}'",
                    model.id, model.role
                ));
            }
            if !is_plain_relative(&model.dir) {
                return bad(format!(
                    "model '{}' dir '{}' is not a plain folder name",
                    model.id, model.dir
                ));
            }
            let mut paths = HashSet::new();
            for file in &model.files {
                if !is_plain_relative(&file.path) {
                    return bad(format!(
                        "'{}' file '{}' is not a plain relative path",
                        model.id, file.path
                    ));
                }
                if !paths.insert(file.path.as_str()) {
                    return bad(format!("'{}' lists '{}' twice", model.id, file.path));
                }
                ensure_loadable(&file.path)?;
                let hash_ok = file.sha256.len() == 64
                    && file
                        .sha256
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
                if !hash_ok && !(model.gated && file.sha256.is_empty()) {
                    return bad(format!(
                        "'{}' file '{}' needs a lowercase 64-digit sha256",
                        model.id, file.path
                    ));
                }
            }
        }
        Ok(())
    }
}

impl ModelSpec {
    /// Checks every pinned file of this model under `models_dir`: present, right size, right
    /// hash. Files without a pinned hash (gated, not yet fetched) are skipped.
    pub fn verify(&self, models_dir: &Path) -> Result<()> {
        for file in &self.files {
            if !file.sha256.is_empty() {
                verify_file(&models_dir.join(&self.dir).join(&file.path), file)?;
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn file_path(&self, models_dir: &Path, file: &str) -> PathBuf {
        models_dir.join(&self.dir).join(file)
    }

    /// The folder to load this model from: the registered place for its id when every file is
    /// there with the right size, else `<models_dir>/<dir>`.
    #[must_use]
    pub fn model_dir(&self, models_dir: &Path, places: &Places) -> PathBuf {
        match places.get(&self.id) {
            Some(p) if p.kind == Kind::Voice && self.is_complete_in(&p.path) => p.path.clone(),
            _ => models_dir.join(&self.dir),
        }
    }

    /// True when every listed file is in `folder` with the listed size.
    #[must_use]
    pub fn is_complete_in(&self, folder: &Path) -> bool {
        !self.files.is_empty()
            && self
                .files
                .iter()
                .all(|f| std::fs::metadata(folder.join(&f.path)).is_ok_and(|m| m.len() == f.bytes))
    }

    /// Like [`Self::verify`], but for the model's own folder.
    pub fn verify_in(&self, dir: &Path) -> Result<()> {
        for file in &self.files {
            if !file.sha256.is_empty() {
                verify_file(&dir.join(&file.path), file)?;
            }
        }
        Ok(())
    }
}

/// The folder of built-in model `id`: its registered place when complete, else
/// `<models_dir>/<id>`.
#[must_use]
pub fn model_folder(id: &str, models_dir: &Path, places: &Places) -> PathBuf {
    match Manifest::built_in() {
        Ok(manifest) => match manifest.model(id) {
            Some(spec) => spec.model_dir(models_dir, places),
            None => models_dir.join(id),
        },
        Err(_) => models_dir.join(id),
    }
}

/// `<models_dir>/<dir>` of the built-in model `id`.
pub(crate) fn default_dir(id: &str, models_dir: &Path) -> Result<PathBuf> {
    let manifest = Manifest::built_in()?;
    let spec = manifest
        .model(id)
        .ok_or_else(|| VoiceError::Manifest(format!("{id} is not listed")))?;
    Ok(models_dir.join(&spec.dir))
}

/// `Refused` unless the file name ends in a loadable extension.
pub fn ensure_loadable(name: &str) -> Result<()> {
    let extension = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension {
        Some(ext) if ALLOWED_EXTENSIONS.contains(&ext.as_str()) => Ok(()),
        _ => Err(VoiceError::Refused(name.to_string())),
    }
}

/// Checks one file against its pinned size and SHA-256.
pub fn verify_file(path: &Path, spec: &FileSpec) -> Result<()> {
    ensure_loadable(&spec.path)?;
    let metadata = std::fs::metadata(path).map_err(|_| VoiceError::Missing {
        path: path.to_path_buf(),
    })?;
    if metadata.len() != spec.bytes {
        return Err(VoiceError::BadHash {
            path: path.to_path_buf(),
            expected: format!("{} bytes", spec.bytes),
            found: format!("{} bytes", metadata.len()),
        });
    }
    let found = sha256_file(path)?;
    if found != spec.sha256 {
        return Err(VoiceError::BadHash {
            path: path.to_path_buf(),
            expected: spec.sha256.clone(),
            found,
        });
    }
    Ok(())
}

pub(crate) fn sha256_file(path: &Path) -> Result<String> {
    let io = |source| VoiceError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut file = File::open(path).map_err(io)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_CHUNK];
    loop {
        let count = file.read(&mut buffer).map_err(io)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// A relative path made only of normal components (no `..`, no drive, no root).
fn is_plain_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(':')
        && Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
