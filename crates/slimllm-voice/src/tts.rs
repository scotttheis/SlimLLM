//! The speaking engine: Pocket TTS run in-process through `ptts` (task 8.23, the design notes).
//! It loads the public weights from `<models_dir>/pocket-tts` after checking every pinned hash,
//! speaks with the stock voices or the user's prepared voices, and checks the cancel flag
//! between audio chunks.

use std::path::{Path, PathBuf};
use std::sync::Once;

use ptts::checkpoint::{Checkpoint, ResolveOptions};
use ptts::preprocess::Lang;
use ptts::synth::{DeviceKind, Quant, SpeechOptions, Synth};
use slimllm_core::voice_config::VoiceConfig;

use crate::error::{Result, VoiceError};
use crate::manifest::{Manifest, default_dir, ensure_loadable, verify_file};
use crate::traits::{Cancel, Tts, VoiceId};
use crate::voice_cache::VoiceCache;

const MODEL_ID: &str = "pocket-tts";

fn model_error(error: impl std::fmt::Display) -> VoiceError {
    VoiceError::Model(error.to_string())
}

/// Finds the voice file for `name`: the user's prepared voices first, then the stock ones.
pub fn find_voice(name: &str, voices_dir: &Path, stock_dir: &Path) -> Result<PathBuf> {
    let valid = !name.is_empty()
        && !name.contains(['/', '\\', ':'])
        && !name.starts_with('.')
        && !name.contains("..");
    if valid {
        for dir in [voices_dir, stock_dir] {
            let path = dir.join(format!("{name}.safetensors"));
            if path.is_file() {
                return Ok(path);
            }
        }
    }
    Err(VoiceError::UnknownVoice(name.to_string()))
}

/// Streams `chunks` into `sink`, stopping as soon as `cancel` is set. Returns whether the
/// whole text was spoken. Split out so the cancel timing can be tested without a model.
pub fn pump<E: std::fmt::Display>(
    chunks: impl Iterator<Item = std::result::Result<Vec<f32>, E>>,
    cancel: &Cancel,
    sink: &mut dyn FnMut(&[f32]),
) -> Result<bool> {
    for chunk in chunks {
        if cancel.is_set() {
            return Ok(false);
        }
        sink(&chunk.map_err(model_error)?);
    }
    Ok(!cancel.is_set())
}

pub struct PocketTts {
    synth: Synth,
    voices_dir: PathBuf,
    stock_dir: PathBuf,
    cache: VoiceCache,
    sample_rate: u32,
}

impl PocketTts {
    /// Loads the speaking model. `config.tts_threads` sets the tensor thread count; the pool is
    /// process-wide, so only the first load in a process decides it.
    pub fn load(config: &VoiceConfig, models_dir: &Path, voices_dir: &Path) -> Result<Self> {
        Self::load_from(config, &default_dir(MODEL_ID, models_dir)?, voices_dir)
    }

    /// Like [`Self::load`], from the model's own folder (its `embeddings` folder is inside).
    pub fn load_from(config: &VoiceConfig, dir: &Path, voices_dir: &Path) -> Result<Self> {
        let manifest = Manifest::built_in()?;
        let spec = manifest
            .model(MODEL_ID)
            .ok_or_else(|| VoiceError::Manifest(format!("{MODEL_ID} is not listed")))?;
        for file in &spec.files {
            verify_file(&dir.join(&file.path), file)?;
        }
        let weights = dir.join("model.safetensors");
        ensure_loadable(&weights.to_string_lossy())?;
        static THREADS: Once = Once::new();
        THREADS.call_once(|| xn::set_num_threads(config.tts_threads));
        let checkpoint = Checkpoint::resolve(
            dir,
            ResolveOptions {
                quant: Quant::default(),
                weights: None,
            },
        )
        .map_err(model_error)?;
        let synth = checkpoint
            .builder(Lang::En)
            .device(DeviceKind::Cpu)
            .build()
            .map_err(model_error)?;
        let sample_rate = synth.sample_rate();
        Ok(Self {
            synth,
            voices_dir: voices_dir.to_path_buf(),
            stock_dir: dir.join("embeddings"),
            cache: VoiceCache::new(),
            sample_rate,
        })
    }

    fn ensure_voice(&mut self, name: &str) -> Result<()> {
        if self.cache.contains(name) {
            self.cache.touch(name);
            return Ok(());
        }
        let path = find_voice(name, &self.voices_dir, &self.stock_dir)?;
        ensure_loadable(&path.to_string_lossy())?;
        self.synth
            .add_voice_file(name, &path)
            .map_err(model_error)?;
        if let Some(old) = self.cache.touch(name) {
            tracing::debug!(voice = %old, "voice left the cache of four (stays registered)");
        }
        Ok(())
    }
}

impl Tts for PocketTts {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn synthesize(
        &mut self,
        text: &str,
        voice: &VoiceId,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.ensure_voice(&voice.0)?;
        let options = SpeechOptions::default().voice(voice.0.clone());
        let stream = self
            .synth
            .stream_with(text, &options)
            .map_err(model_error)?;
        // Dropping the stream (also on cancel) stops and joins the generation threads.
        pump(stream, cancel, sink)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "tts_tests.rs"]
mod tests;
