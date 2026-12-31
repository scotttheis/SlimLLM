//! Fake engines for tests: no models, no sound card. Used by this crate's tests and, from task
//! 8.27 on, by the runtime and GUI tests (the design notes §3 Tests).

use std::collections::VecDeque;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, MutexGuard};

use slimllm_core::voice_config::VoiceConfig;

use crate::error::{Result, VoiceError};
use crate::traits::{
    AudioIn, AudioOut, Cancel, EngineFactory, FRAME_SAMPLES, Stt, Tts, Vad, VoiceId,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Emits a fixed list of frames, then stops.
pub struct FakeIn {
    pub frames: Vec<[f32; FRAME_SAMPLES]>,
    stopped: bool,
}

impl FakeIn {
    #[must_use]
    pub fn new(frames: Vec<[f32; FRAME_SAMPLES]>) -> Self {
        Self {
            frames,
            stopped: false,
        }
    }
    #[must_use]
    pub fn was_stopped(&self) -> bool {
        self.stopped
    }
}

impl AudioIn for FakeIn {
    fn start(&mut self, frames: SyncSender<[f32; FRAME_SAMPLES]>) -> Result<()> {
        for frame in &self.frames {
            if frames.send(*frame).is_err() {
                break;
            }
        }
        Ok(())
    }
    fn stop(&mut self) {
        self.stopped = true;
    }
}

/// Records everything played; `stop` clears the "playing" state.
#[derive(Default)]
pub struct FakeOut {
    played: Mutex<Vec<(usize, u32)>>,
    playing: Mutex<bool>,
    stops: Mutex<usize>,
    queued: Mutex<std::time::Duration>,
    paused: Mutex<bool>,
    broken: Mutex<bool>,
}

impl FakeOut {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    /// `(samples, rate)` of every chunk played since the last `stop`.
    pub fn played(&self) -> Vec<(usize, u32)> {
        lock(&self.played).clone()
    }
    pub fn stop_count(&self) -> usize {
        *lock(&self.stops)
    }
    #[must_use]
    pub fn is_paused(&self) -> bool {
        *lock(&self.paused)
    }
    /// While set there is no device, and `play` fails.
    pub fn set_broken(&self, broken: bool) {
        *lock(&self.broken) = broken;
    }
    /// Pretends this much sound is still waiting to be heard.
    pub fn set_queued(&self, queued: std::time::Duration) {
        *lock(&self.queued) = queued;
    }
}

impl AudioOut for FakeOut {
    fn is_waiting(&self) -> bool {
        *lock(&self.broken)
    }
    fn play(&self, chunk: &[f32], sample_rate: u32) -> Result<()> {
        if self.is_waiting() {
            return Err(VoiceError::Device("no output".into()));
        }
        lock(&self.played).push((chunk.len(), sample_rate));
        *lock(&self.playing) = true;
        Ok(())
    }
    fn stop(&self) {
        lock(&self.played).clear();
        *lock(&self.playing) = false;
        *lock(&self.stops) += 1;
    }
    fn is_playing(&self) -> bool {
        *lock(&self.playing)
    }
    fn set_paused(&self, paused: bool) {
        *lock(&self.paused) = paused;
    }
    fn queued(&self) -> Option<std::time::Duration> {
        Some(*lock(&self.queued))
    }
}

/// Returns scripted probabilities, then `fallback` forever.
pub struct FakeVad {
    script: VecDeque<f32>,
    fallback: f32,
    pub resets: usize,
}

impl FakeVad {
    pub fn new(script: impl IntoIterator<Item = f32>, fallback: f32) -> Self {
        Self {
            script: script.into_iter().collect(),
            fallback,
            resets: 0,
        }
    }
}

impl Vad for FakeVad {
    fn speech_prob(&mut self, _frame: &[f32; FRAME_SAMPLES]) -> f32 {
        self.script.pop_front().unwrap_or(self.fallback)
    }
    fn reset(&mut self) {
        self.resets += 1;
    }
}

/// Answers with scripted texts in order; an empty script answers an empty string.
pub struct FakeStt {
    answers: VecDeque<String>,
}

impl FakeStt {
    pub fn new(answers: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            answers: answers.into_iter().map(Into::into).collect(),
        }
    }
}

impl Stt for FakeStt {
    fn transcribe(&mut self, _pcm: &[f32], cancel: &Cancel) -> Result<String> {
        if cancel.is_set() {
            return Ok(String::new());
        }
        Ok(self.answers.pop_front().unwrap_or_default())
    }
}

/// Speaks only voices in `voices`; produces `chunks` chunks of `chunk_len` samples per call and
/// checks `cancel` before each one (so a cancel lands within one chunk).
pub struct FakeTts {
    pub voices: Vec<String>,
    pub chunks: usize,
    pub chunk_len: usize,
    pub rate: u32,
}

impl FakeTts {
    #[must_use]
    pub fn new(voices: &[&str]) -> Self {
        Self {
            voices: voices.iter().map(|v| (*v).to_string()).collect(),
            chunks: 4,
            chunk_len: 2400,
            rate: 24_000,
        }
    }
}

impl Tts for FakeTts {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn synthesize(
        &mut self,
        _text: &str,
        voice: &VoiceId,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<()> {
        if !self.voices.contains(&voice.0) {
            return Err(VoiceError::UnknownVoice(voice.0.clone()));
        }
        let chunk = vec![0.1f32; self.chunk_len];
        for _ in 0..self.chunks {
            if cancel.is_set() {
                return Ok(());
            }
            sink(&chunk);
        }
        Ok(())
    }
}

/// Builds fakes; `fail` makes the named engine fail ("audio_in", "audio_out", "vad", "stt",
/// "tts") so load-failure paths can be tested.
pub struct FakeFactory {
    pub fail: Option<&'static str>,
    pub out: Arc<FakeOut>,
}

impl FakeFactory {
    #[must_use]
    pub fn new() -> Self {
        Self {
            fail: None,
            out: FakeOut::new(),
        }
    }
    fn check(&self, what: &'static str) -> Result<()> {
        if self.fail == Some(what) {
            Err(VoiceError::Model(format!("fake {what} failed to load")))
        } else {
            Ok(())
        }
    }
}

impl Default for FakeFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineFactory for FakeFactory {
    fn audio_in(&self, _config: &VoiceConfig) -> Result<Box<dyn AudioIn>> {
        self.check("audio_in")?;
        Ok(Box::new(FakeIn::new(Vec::new())))
    }
    fn audio_out(&self, _config: &VoiceConfig) -> Result<Arc<dyn AudioOut>> {
        self.check("audio_out")?;
        Ok(Arc::clone(&self.out) as Arc<dyn AudioOut>)
    }
    fn vad(&self, _config: &VoiceConfig) -> Result<Box<dyn Vad>> {
        self.check("vad")?;
        Ok(Box::new(FakeVad::new([], 0.0)))
    }
    fn stt(&self, _config: &VoiceConfig) -> Result<Box<dyn Stt>> {
        self.check("stt")?;
        Ok(Box::new(FakeStt::new(Vec::<String>::new())))
    }
    fn tts(&self, config: &VoiceConfig) -> Result<Box<dyn Tts>> {
        self.check("tts")?;
        Ok(Box::new(FakeTts::new(&[config.voice.as_str()])))
    }
}

#[cfg(test)]
#[path = "fakes_tests.rs"]
mod tests;
