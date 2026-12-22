//! On-disk copy of what was read from a reference clip (speaker vector `[enc_dim]`, optional
//! ICL codes `[frames, 16]`). The key names the model folder and a SHA-256 over the model
//! weights' size and modified time, the clip and its transcript, so a changed clip, transcript
//! or model never reads a stale file. Files are derived data: safe to delete.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::qwen_clone::{ClonePrompt, IclPrompt};

/// Bumped whenever the meaning of the stored values changes; other versions are recomputed.
const FORMAT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct CachedPrompt {
    #[serde(default)]
    format_version: u32,
    speaker: Vec<f32>,
    codes: Option<Vec<[u32; 16]>>,
    ref_text: Option<String>,
    message: Option<String>,
}

fn file_for(dir: &Path, key: &str) -> std::path::PathBuf {
    dir.join(format!("{key}.json"))
}

/// Reads a cached prompt; a missing or damaged file is simply "not cached".
pub(super) fn read_cached(dir: &Path, key: &str) -> Option<ClonePrompt> {
    let text = std::fs::read_to_string(file_for(dir, key)).ok()?;
    let cached: CachedPrompt = serde_json::from_str(&text).ok()?;
    if cached.format_version != FORMAT_VERSION || cached.speaker.is_empty() {
        return None;
    }
    let icl = match (cached.codes, cached.ref_text) {
        (Some(codes), Some(ref_text)) => Some(IclPrompt { codes, ref_text }),
        _ => None,
    };
    Some(ClonePrompt {
        speaker: cached.speaker,
        icl,
        message: cached.message,
    })
}

/// Saves a prompt. Failure only costs a recompute next time, so it is logged, not returned.
pub(super) fn write_cached(dir: &Path, key: &str, prompt: &ClonePrompt) {
    let cached = CachedPrompt {
        format_version: FORMAT_VERSION,
        speaker: prompt.speaker.clone(),
        codes: prompt.icl.as_ref().map(|icl| icl.codes.clone()),
        ref_text: prompt.icl.as_ref().map(|icl| icl.ref_text.clone()),
        message: prompt.message.clone(),
    };
    let result = std::fs::create_dir_all(dir).and_then(|()| {
        let json = serde_json::to_string(&cached).map_err(std::io::Error::other)?;
        let temp = file_for(dir, &format!("{key}.tmp"));
        std::fs::write(&temp, json)?;
        std::fs::rename(&temp, file_for(dir, key))
    });
    if let Err(error) = result {
        tracing::warn!(%error, "could not save the voice cache");
    }
}
