//! A fake engine for tests and for building the window without a GPU: a sine wave per voice,
//! optional delays, and failures on chosen texts. No model files are read.

use std::collections::HashSet;
use std::time::Duration;

use slimllm_core::audio_config::AudioConfig;

use crate::error::AudioError;
use crate::traits::{
    Cancel, Device, EngineFactory, EngineInfo, ModelEntry, SpeakRequest, SpeechEngine, VoiceRef,
};

/// Samples handed to the sink at a time; cancel is checked between chunks.
const CHUNK: usize = 2_400;
const SECONDS_PER_CHAR: f32 = 0.05;
const PRESETS: [&str; 3] = ["alice", "bob", "carol"];

pub struct FakeEngine {
    info: EngineInfo,
    delay_per_chunk: Duration,
    failing: HashSet<String>,
}

impl FakeEngine {
    #[must_use]
    pub fn new() -> Self {
        Self {
            info: EngineInfo {
                id: "fake".into(),
                name: "Fake engine".into(),
                sample_rate: 24_000,
                can_clone: true,
                has_presets: true,
                takes_style: false,
                native_speed: true,
                streams: true,
            },
            delay_per_chunk: Duration::ZERO,
            failing: HashSet::new(),
        }
    }

    /// Waits this long after every chunk, so tests can cancel mid-line.
    #[must_use]
    pub fn with_delay(mut self, per_chunk: Duration) -> Self {
        self.delay_per_chunk = per_chunk;
        self
    }

    /// Makes `synthesize` fail for exactly this text.
    #[must_use]
    pub fn failing_on(mut self, text: &str) -> Self {
        self.failing.insert(text.to_owned());
        self
    }

    #[must_use]
    pub fn with_info(mut self, info: EngineInfo) -> Self {
        self.info = info;
        self
    }

    /// The tone frequency used for a voice: the same voice always sounds the same.
    pub fn frequency_for(voice: &VoiceRef) -> f32 {
        let key = match voice {
            VoiceRef::Preset(name) => name.clone(),
            VoiceRef::Prompt(path) => path.to_string_lossy().into_owned(),
            VoiceRef::Clip { wav, .. } => wav.to_string_lossy().into_owned(),
        };
        let sum: u32 = key.bytes().map(u32::from).sum();
        200.0 + (sum % 40) as f32 * 10.0
    }
}

impl Default for FakeEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeechEngine for FakeEngine {
    fn info(&self) -> &EngineInfo {
        &self.info
    }

    fn presets(&self) -> Vec<String> {
        PRESETS.iter().map(|name| (*name).to_owned()).collect()
    }

    fn synthesize(
        &mut self,
        req: &SpeakRequest,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<(), AudioError> {
        if let VoiceRef::Preset(name) = req.voice
            && !PRESETS.contains(&name.as_str())
        {
            return Err(AudioError::UnknownVoice(name.clone()));
        }
        if self.failing.contains(req.text) {
            return Err(AudioError::Engine(format!(
                "the fake engine was told to fail on '{}'",
                req.text
            )));
        }
        let rate = self.info.sample_rate as f32;
        let speed = req.speed.max(0.1);
        let seconds = req.text.chars().count() as f32 * SECONDS_PER_CHAR / speed;
        let total = (seconds * rate) as usize;
        let step = std::f32::consts::TAU * Self::frequency_for(req.voice) / rate;
        let mut done = 0;
        while done < total {
            if cancel.is_cancelled() {
                return Err(AudioError::Cancelled);
            }
            let end = (done + CHUNK).min(total);
            let chunk: Vec<f32> = (done..end).map(|n| 0.5 * (step * n as f32).sin()).collect();
            sink(&chunk);
            done = end;
            if !self.delay_per_chunk.is_zero() {
                std::thread::sleep(self.delay_per_chunk);
            }
        }
        Ok(())
    }
}

/// A factory with one installed model, `fake`, that loads a `FakeEngine`.
#[derive(Default)]
pub struct FakeFactory;

impl EngineFactory for FakeFactory {
    fn installed(&self, _cfg: &AudioConfig) -> Vec<ModelEntry> {
        vec![ModelEntry {
            id: "fake".into(),
            engine: "fake".into(),
            dir: std::path::PathBuf::new(),
            approx_vram_mb: 0,
        }]
    }

    fn load(
        &self,
        model: &ModelEntry,
        _device: Device,
    ) -> Result<Box<dyn SpeechEngine>, AudioError> {
        if model.id == "fake" {
            Ok(Box::new(FakeEngine::new()))
        } else {
            Err(AudioError::UnknownModel(model.id.clone()))
        }
    }
}

#[cfg(test)]
#[path = "fakes_tests.rs"]
mod tests;
