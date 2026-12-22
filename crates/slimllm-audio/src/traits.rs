//! The fixed interfaces of the Audio engines (the design notes §4).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use slimllm_core::audio_config::AudioConfig;
pub use slimllm_core::audio_config::AudioDevice as Device;

use crate::error::AudioError;

/// A flag the window or worker sets to stop a synthesis between chunks (shared with the
/// downloader in `slimllm_core::download`). Clones share it.
pub use slimllm_core::download::Cancel;

/// What a loaded engine can do; the window only offers these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineInfo {
    pub id: String,
    pub name: String,
    pub sample_rate: u32,
    pub can_clone: bool,
    pub has_presets: bool,
    pub takes_style: bool,
    pub native_speed: bool,
    pub streams: bool,
}

/// Which voice to speak with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceRef {
    Preset(String),
    /// A converted voice prompt (`.safetensors`).
    Prompt(PathBuf),
    /// A reference recording and, if known, what it says.
    Clip {
        wav: PathBuf,
        transcript: Option<String>,
    },
}

pub struct SpeakRequest<'a> {
    pub text: &'a str,
    pub voice: &'a VoiceRef,
    pub speed: f32,
    pub style: Option<&'a str>,
    pub seed: Option<u64>,
}

/// A loaded speech model. One worker thread owns it, so it needs `Send` but not `Sync`.
pub trait SpeechEngine: Send {
    fn info(&self) -> &EngineInfo;
    fn presets(&self) -> Vec<String>;
    /// Speaks `req.text`, handing mono samples at `info().sample_rate` to `sink` as they are
    /// made. Checks `cancel` between chunks and returns `Err(AudioError::Cancelled)`.
    fn synthesize(
        &mut self,
        req: &SpeakRequest,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<(), AudioError>;
}

/// An installed model: which engine runs it and where its files are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelEntry {
    pub id: String,
    pub engine: String,
    pub dir: PathBuf,
    pub approx_vram_mb: u32,
}

/// Finds installed models and loads them. The real factory comes in task 9.5; tests and the
/// window use `fakes::FakeFactory`.
pub trait EngineFactory: Send + Sync {
    fn installed(&self, cfg: &AudioConfig) -> Vec<ModelEntry>;
    fn load(&self, model: &ModelEntry, device: Device)
    -> Result<Box<dyn SpeechEngine>, AudioError>;
}
