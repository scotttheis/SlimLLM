//! Errors of the Voice crate. A voice failure must never crash the app: callers turn these into
//! the `Error` state and a message (the design notes §3, Lifecycle).

use std::path::PathBuf;

use slimllm_sound::SoundError;

pub type Result<T> = std::result::Result<T, VoiceError>;

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("Voice model list is invalid: {0}")]
    Manifest(String),
    #[error(
        "Voice file '{path}' does not match its pinned SHA-256 (expected {expected}, found {found})"
    )]
    BadHash {
        path: PathBuf,
        expected: String,
        found: String,
    },
    #[error("Voice file '{path}' is missing; run scripts/fetch-voice-models.sh")]
    Missing { path: PathBuf },
    #[error("Refused to load '{0}': only .safetensors, .onnx and .json files are loaded")]
    Refused(String),
    #[error("Audio device problem: {0}")]
    Device(String),
    #[error("Voice model problem: {0}")]
    Model(String),
    #[error("Unknown voice '{0}'")]
    UnknownVoice(String),
    #[error("Voice input rejected: {0}")]
    Input(String),
    #[error("Could not read '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Sound(#[from] SoundError),
}
