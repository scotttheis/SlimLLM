//! `slimllm voice prepare`: turns the user's .wav clips into voice files once (task 8.22).
//!
//! Rules (the design notes §3): at least 3 s; only the first 10 s are used (the model's own
//! limit); anything that is not a usable .wav is skipped with a reason and the batch keeps going;
//! a metadata JSON is written next to each voice; source files are only ever read (Rule 11).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use slimllm_sound::resample::resample_mono;
use slimllm_sound::wav::read_wav;

use crate::error::{Result, VoiceError};
use crate::manifest::sha256_file;

/// Sample rate the cloning encoder works at.
pub const ENCODER_RATE: u32 = 24_000;
pub const MIN_SECONDS: f32 = 3.0;
pub const MAX_SECONDS: f32 = 10.0;
const METADATA_VERSION: u32 = 1;

/// Turns 24 kHz mono speech into a voice file at `out`. The real one wraps the Pocket TTS
/// encoder; tests use a fake.
pub trait VoiceEncoder {
    fn encode_to_file(&mut self, pcm_24k: &[f32], out: &Path) -> Result<()>;
}

/// Builds the cloning encoder from the voice models folder.
pub type EncoderFactory = std::sync::Arc<
    dyn Fn(&Path) -> std::result::Result<Box<dyn VoiceEncoder>, String> + Send + Sync,
>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct VoiceMetadata {
    pub format_version: u32,
    pub name: String,
    pub source: String,
    pub source_sha256: String,
    pub model_revision: String,
    pub seconds_used: String,
    pub created_unix: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Prepared {
        name: String,
    },
    /// Already prepared and `--force` was not given.
    Exists {
        name: String,
    },
    Skipped {
        source: PathBuf,
        reason: String,
    },
}

pub struct Options {
    /// Only valid when exactly one file is prepared.
    pub name: Option<String>,
    pub force: bool,
    /// Recorded in the metadata (the cloning model's pinned revision).
    pub model_revision: String,
}

/// Prepares every .wav among `sources` (files, or folders whose top-level .wav files count).
pub fn prepare(
    sources: &[PathBuf],
    voices_dir: &Path,
    encoder: &mut dyn VoiceEncoder,
    options: &Options,
) -> Result<Vec<Outcome>> {
    let files = collect(sources)?;
    if options.name.is_some() && files.len() != 1 {
        return Err(VoiceError::Input(
            "--name works with exactly one file".into(),
        ));
    }
    std::fs::create_dir_all(voices_dir).map_err(|source| VoiceError::Io {
        path: voices_dir.to_path_buf(),
        source,
    })?;
    let mut outcomes = Vec::new();
    for file in files {
        outcomes.push(prepare_one(&file, voices_dir, encoder, options));
    }
    Ok(outcomes)
}

fn prepare_one(
    file: &Path,
    voices_dir: &Path,
    encoder: &mut dyn VoiceEncoder,
    options: &Options,
) -> Outcome {
    let skip = |reason: String| Outcome::Skipped {
        source: file.to_path_buf(),
        reason,
    };
    let is_wav = file
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if !is_wav {
        return skip("not a .wav file (convert it to .wav first)".into());
    }
    let name = match options.name.clone().or_else(|| stem_name(file)) {
        Some(name) if valid_name(&name) => name,
        _ => return skip("the file name cannot be used as a voice name".into()),
    };
    let voice_path = voices_dir.join(format!("{name}.safetensors"));
    if voice_path.exists() && !options.force {
        return Outcome::Exists { name };
    }
    match build(file, &name, &voice_path, encoder, options) {
        Ok(()) => Outcome::Prepared { name },
        Err(error) => skip(error.to_string()),
    }
}

fn build(
    file: &Path,
    name: &str,
    voice_path: &Path,
    encoder: &mut dyn VoiceEncoder,
    options: &Options,
) -> Result<()> {
    let (samples, rate) = read_wav(file)?;
    let mut pcm = if rate == ENCODER_RATE {
        samples
    } else {
        resample_mono(&samples, rate, ENCODER_RATE)?
    };
    let seconds = pcm.len() as f32 / ENCODER_RATE as f32;
    if seconds < MIN_SECONDS {
        return Err(VoiceError::Input(format!(
            "only {seconds:.1} s of audio; at least {MIN_SECONDS} s is needed"
        )));
    }
    pcm.truncate((MAX_SECONDS * ENCODER_RATE as f32) as usize);
    let used = pcm.len() as f32 / ENCODER_RATE as f32;

    // Write to a temporary name, then rename, so a failed run never leaves half a voice.
    let temp = voice_path.with_extension("safetensors.part");
    encoder.encode_to_file(&pcm, &temp)?;
    let metadata = VoiceMetadata {
        format_version: METADATA_VERSION,
        name: name.to_string(),
        source: file.display().to_string(),
        source_sha256: sha256_file(file)?,
        model_revision: options.model_revision.clone(),
        seconds_used: format!("{used:.1}"),
        created_unix: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    };
    let json = serde_json::to_string_pretty(&metadata)
        .map_err(|e| VoiceError::Input(format!("metadata: {e}")))?;
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| VoiceError::Io { path, source }
    };
    std::fs::write(voice_path.with_extension("json"), json)
        .map_err(io(&voice_path.with_extension("json")))?;
    std::fs::rename(&temp, voice_path).map_err(io(voice_path))?;
    Ok(())
}

/// Voice names (and so file names) are letters, digits, `-` and `_`.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The voice name a file in the user's folder would get, if it can be used as one.
#[must_use]
pub fn voice_name(file: &Path) -> Option<String> {
    stem_name(file).filter(|name| valid_name(name))
}

fn stem_name(file: &Path) -> Option<String> {
    file.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.replace(' ', "_"))
}

fn collect(sources: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for source in sources {
        if source.is_dir() {
            let entries = std::fs::read_dir(source).map_err(|e| VoiceError::Io {
                path: source.clone(),
                source: e,
            })?;
            let mut inner: Vec<PathBuf> = entries
                .filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|p| p.is_file())
                // Reference texts and other files in a voice folder are not audio.
                .filter(|p| !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")))
                .collect();
            inner.sort();
            files.extend(inner);
        } else if source.is_file() {
            files.push(source.clone());
        } else {
            return Err(VoiceError::Missing {
                path: source.clone(),
            });
        }
    }
    Ok(files)
}

/// Names of the prepared voices in `voices_dir`, sorted.
#[must_use]
pub fn list_prepared(voices_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(voices_dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "safetensors"))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(String::from))
        .collect();
    names.sort();
    names
}

#[cfg(test)]
#[path = "prepare_tests.rs"]
mod tests;
