//! The real engines behind [`EngineFactory`]: the microphone (or a WAV file standing in for
//! one), the speakers, Silero, Moonshine and Pocket TTS. The GUI builds one of these and hands it
//! to the runtime; tests use fakes instead.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use slimllm_core::models::places::Places;
use slimllm_core::voice_config::VoiceConfig;
use slimllm_sound::CpalOut;

use crate::audio_in::MicIn;
use crate::error::{Result, VoiceError};
use crate::file_in::FileMic;
use crate::manifest::Manifest;
use crate::stt::MoonshineStt;
use crate::traits::{AudioIn, AudioOut, EngineFactory, Stt, Tts, Vad};
use crate::tts::PocketTts;
use crate::vad::SileroVad;

pub struct RealFactory {
    data_dir: PathBuf,
    install_dir: PathBuf,
}

impl RealFactory {
    /// Keeps voice models and user data under one folder; use `new_with_install_dir` to separate them.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self {
            install_dir: data_dir.clone(),
            data_dir,
        }
    }

    /// Keeps voice recordings and generated files in `data_dir`; model downloads use
    /// `install_dir`.
    pub fn new_with_install_dir(
        data_dir: impl Into<PathBuf>,
        install_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            data_dir: data_dir.into(),
            install_dir: install_dir.into(),
        }
    }
}

impl RealFactory {
    /// The folder model `id` loads from: its registered place, else under `[voice] models_dir`.
    fn model_folder(&self, config: &VoiceConfig, id: &str) -> Result<PathBuf> {
        let manifest = Manifest::built_in()?;
        let spec = manifest
            .model(id)
            .ok_or_else(|| VoiceError::Manifest(format!("{id} is not listed")))?;
        let places = Places::load(&self.data_dir);
        Ok(spec.model_dir(&config.resolve_models_dir(&self.install_dir), &places))
    }
}

/// Adapts the sound crate's output to the voice crate's trait.
struct Speakers(CpalOut);

impl AudioOut for Speakers {
    fn play(&self, chunk: &[f32], sample_rate: u32) -> Result<()> {
        slimllm_sound::AudioOut::play(&self.0, chunk, sample_rate).map_err(VoiceError::from)
    }
    fn stop(&self) {
        slimllm_sound::AudioOut::stop(&self.0);
    }
    fn is_playing(&self) -> bool {
        slimllm_sound::AudioOut::is_playing(&self.0)
    }
    fn set_paused(&self, paused: bool) {
        self.0.set_paused(paused);
    }
    fn queued(&self) -> Option<std::time::Duration> {
        slimllm_sound::AudioOut::queued(&self.0)
    }
}

impl EngineFactory for RealFactory {
    fn audio_in(&self, config: &VoiceConfig) -> Result<Box<dyn AudioIn>> {
        Ok(match config.input_file() {
            Some(file) => Box::new(FileMic::open(Path::new(file), true)?),
            None => Box::new(MicIn::new(&config.input_device)),
        })
    }

    fn audio_out(&self, config: &VoiceConfig) -> Result<Arc<dyn AudioOut>> {
        Ok(Arc::new(Speakers(CpalOut::new(&config.output_device)?)))
    }

    fn vad(&self, config: &VoiceConfig) -> Result<Box<dyn Vad>> {
        Ok(Box::new(SileroVad::load_from(
            &self.model_folder(config, "silero-vad")?,
        )?))
    }

    fn stt(&self, config: &VoiceConfig) -> Result<Box<dyn Stt>> {
        Ok(Box::new(MoonshineStt::load_from(
            &self.model_folder(config, "moonshine-base-en")?,
        )?))
    }

    fn tts(&self, config: &VoiceConfig) -> Result<Box<dyn Tts>> {
        Ok(Box::new(PocketTts::load_from(
            config,
            &self.model_folder(config, "pocket-tts")?,
            &config.resolve_voices_dir(&self.data_dir),
        )?))
    }
}
