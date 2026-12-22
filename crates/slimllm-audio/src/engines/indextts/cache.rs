//! On-disk copy of what was read from a reference clip, so the conditioning models are never
//! loaded for a clip that was heard before (VOICE_CLONE_PLAN section 10.4). One `.safetensors`
//! file per clip; the key names the engine, the converted weights (sizes and modified times)
//! and the clip's SHA-256. Files are derived data: safe to delete. Any damaged, missing or
//! other-version file simply means "compute again".

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use candle_core::{DType, Device, Tensor};
use sha2::{Digest, Sha256};

/// Bumped whenever the meaning of the stored tensors changes; other versions are recomputed.
const FORMAT_VERSION: &str = "1";
const ENGINE_ID: &str = "indextts2";

/// What the speaking loop needs from a clip, all F32.
#[derive(Clone)]
pub(super) struct CachedClip {
    /// GPT speaker latents `[1, 32, 1280]`.
    pub(super) speaker_latents: Tensor,
    /// GPT emotion vector `[1, 1280]`.
    pub(super) emovec: Tensor,
    /// CAMPPlus timbre vector `[1, 192]`.
    pub(super) style: Tensor,
    /// Reference mel `[1, 80, M]`.
    pub(super) ref_mel: Tensor,
    /// Length-regulated semantic prompt `[1, M, 512]`.
    pub(super) prompt_condition: Tensor,
}

impl CachedClip {
    fn named(&self) -> [(&'static str, &Tensor); 5] {
        [
            ("speaker_latents", &self.speaker_latents),
            ("emovec", &self.emovec),
            ("style", &self.style),
            ("ref_mel", &self.ref_mel),
            ("prompt_condition", &self.prompt_condition),
        ]
    }
}

/// Sizes and modified times of the given files, joined; a missing file adds a marker.
pub(super) fn weights_stamp(files: &[PathBuf]) -> String {
    files
        .iter()
        .map(|file| {
            std::fs::metadata(file).map_or_else(
                |_| "missing".to_string(),
                |meta| {
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |since| since.as_nanos());
                    format!("{}-{modified}", meta.len())
                },
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The cache key: engine id, weights stamp and the SHA-256 of the clip's bytes.
pub(super) fn cache_key(stamp: &str, clip_bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(ENGINE_ID.as_bytes());
    hasher.update([0]);
    hasher.update(stamp.as_bytes());
    hasher.update([0]);
    hasher.update(clip_bytes);
    hex::encode(hasher.finalize())
}

fn file_for(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.safetensors"))
}

/// Reads a cached clip onto `device`; a missing, damaged or other-version file is `None`.
pub(super) fn read_cached(dir: &Path, key: &str, device: &Device) -> Option<CachedClip> {
    let bytes = std::fs::read(file_for(dir, key)).ok()?;
    let (_, header) = safetensors::SafeTensors::read_metadata(&bytes).ok()?;
    let metadata = header.metadata().as_ref()?;
    if metadata.get("format_version").map(String::as_str) != Some(FORMAT_VERSION)
        || metadata.get("key").map(String::as_str) != Some(key)
    {
        return None;
    }
    let mut tensors = candle_core::safetensors::load_buffer(&bytes, device).ok()?;
    let mut take = |name: &str| {
        tensors
            .remove(name)
            .and_then(|tensor| tensor.to_dtype(DType::F32).ok())
    };
    Some(CachedClip {
        speaker_latents: take("speaker_latents")?,
        emovec: take("emovec")?,
        style: take("style")?,
        ref_mel: take("ref_mel")?,
        prompt_condition: take("prompt_condition")?,
    })
}

/// Saves a clip. Failure only costs a recompute next time, so it is logged, not returned.
pub(super) fn write_cached(dir: &Path, key: &str, clip: &CachedClip) {
    if let Err(error) = try_write(dir, key, clip) {
        tracing::warn!(%error, "could not save the IndexTTS-2 voice cache");
    }
}

fn try_write(dir: &Path, key: &str, clip: &CachedClip) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut host = Vec::new();
    for (name, tensor) in clip.named() {
        let tensor = tensor
            .to_dtype(DType::F32)
            .and_then(|t| t.to_device(&Device::Cpu))
            .and_then(|t| t.contiguous())
            .map_err(|e| e.to_string())?;
        host.push((name, tensor));
    }
    let metadata = HashMap::from([
        ("format_version".to_string(), FORMAT_VERSION.to_string()),
        ("engine".to_string(), ENGINE_ID.to_string()),
        ("key".to_string(), key.to_string()),
    ]);
    let temp = dir.join(format!("{key}.tmp"));
    safetensors::tensor::serialize_to_file(
        host.iter().map(|(name, tensor)| (*name, tensor)),
        Some(metadata),
        &temp,
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(&temp, file_for(dir, key)).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
