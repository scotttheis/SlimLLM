use std::path::PathBuf;

/// Errors returned by sound output, conversion, and WAV helpers.
#[derive(Debug, thiserror::Error)]
pub enum SoundError {
    #[error("No output device is available: {0}")]
    NoOutputDevice(String),
    #[error("No input device is available: {0}")]
    NoInputDevice(String),
    #[error("Could not open the audio output stream: {0}")]
    StreamConfig(String),
    #[error("Could not read WAV file '{path}': {source}")]
    WavRead {
        path: PathBuf,
        #[source]
        source: hound::Error,
    },
    #[error("Could not write WAV file '{path}': {source}")]
    WavWrite {
        path: PathBuf,
        #[source]
        source: hound::Error,
    },
    #[error("Could not resample audio: {0}")]
    Resample(String),
    #[error("Invalid audio input: {0}")]
    InvalidInput(String),
}
