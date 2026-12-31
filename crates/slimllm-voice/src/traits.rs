//! The seams of the Voice crate (the design notes §4). Real engines and fakes implement these,
//! so the runtime, the GUI and the tests never depend on a sound card or a model.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;

use slimllm_core::voice_config::VoiceConfig;

use crate::error::Result;

/// Samples in one microphone frame at 16 kHz (the VAD window).
pub const FRAME_SAMPLES: usize = 512;
/// Microphone and recognition sample rate.
pub const INPUT_RATE: u32 = 16_000;

/// Name of a prepared voice (a `<name>.safetensors` file in the voices folder).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VoiceId(pub String);

impl VoiceId {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

/// Cheap, clonable cancel flag shared between the caller and a worker.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// A microphone (or a WAV file standing in for one). Emits 16 kHz mono frames of
/// [`FRAME_SAMPLES`] samples. The channel is bounded: when the consumer is slow the producer
/// drops the oldest data rather than blocking an audio callback.
pub trait AudioIn: Send {
    fn start(&mut self, frames: SyncSender<[f32; FRAME_SAMPLES]>) -> Result<()>;
    /// Stops the source and releases the device; safe to call twice.
    fn stop(&mut self);
}

/// Speaker output. `play` only queues; `stop` empties the queue within 50 ms.
pub trait AudioOut: Send + Sync {
    fn play(&self, chunk: &[f32], sample_rate: u32) -> Result<()>;
    fn stop(&self);
    fn is_playing(&self) -> bool;
    /// Holds or releases the sound; nothing queued is lost.
    fn set_paused(&self, _paused: bool) {}
    /// The device is gone and its sound waits for the next one: nothing is heard now.
    fn is_waiting(&self) -> bool {
        false
    }
    /// Sound queued and not yet heard, when the output can tell.
    fn queued(&self) -> Option<std::time::Duration> {
        None
    }
}

/// Voice activity detection on one frame.
pub trait Vad: Send {
    fn speech_prob(&mut self, frame: &[f32; FRAME_SAMPLES]) -> f32;
    fn reset(&mut self);
}

/// Speech to text for one finished utterance (16 kHz mono).
pub trait Stt: Send {
    fn transcribe(&mut self, pcm_16k: &[f32], cancel: &Cancel) -> Result<String>;
}

/// Text to speech. Chunks go to `sink` as they are produced; `cancel` is checked between chunks.
pub trait Tts: Send {
    fn sample_rate(&self) -> u32;
    fn synthesize(
        &mut self,
        text: &str,
        voice: &VoiceId,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<()>;
}

/// Builds the engines. The real factory lives with the engines (tasks 8.21 to 8.26); the fake
/// one is in [`crate::fakes`].
pub trait EngineFactory: Send + Sync {
    fn audio_in(&self, config: &VoiceConfig) -> Result<Box<dyn AudioIn>>;
    fn audio_out(&self, config: &VoiceConfig) -> Result<Arc<dyn AudioOut>>;
    fn vad(&self, config: &VoiceConfig) -> Result<Box<dyn Vad>>;
    fn stt(&self, config: &VoiceConfig) -> Result<Box<dyn Stt>>;
    fn tts(&self, config: &VoiceConfig) -> Result<Box<dyn Tts>>;
}
