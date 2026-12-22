//! Speech in and out for SlimLLM: Pocket TTS speaking, Moonshine listening, Silero voice
//! activity detection (the design notes). Task 8.20 is the skeleton: the seams (`traits`),
//! fakes, the model list with its hash and pickle checks, the settings struct and a WAV file
//! that can stand in for the microphone. Engines, devices and the runtime follow in 8.21-8.27.
//!
//! This crate never depends on egui and never calls llama-server.

pub mod audio_in;
pub mod bundled;
pub mod clean;
pub mod encoder;
pub mod engines;
pub mod error;
pub mod fakes;
pub mod file_in;
pub mod gate;
pub mod hub;
mod listen;
pub mod manifest;
pub mod prepare;
pub mod runtime;
pub mod segmenter;
pub mod sentences;
pub mod settings;
pub mod speaker;
pub mod state;
pub mod stt;
pub mod traits;
pub mod tts;
pub mod vad;
pub mod voice_cache;
pub mod wer;

pub use error::{Result, VoiceError};
pub use manifest::{FileSpec, Manifest, ModelSpec};
pub use settings::VoiceSettings;
pub use slimllm_sound as sound;
pub use traits::{
    AudioIn, AudioOut, Cancel, EngineFactory, FRAME_SAMPLES, INPUT_RATE, Stt, Tts, Vad, VoiceId,
};
