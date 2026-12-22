//! Errors of the Audio crate. Messages are written for the user: they say what to do next.

use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// A settings or shared-library problem (for example a bad `[audio]` value).
    #[error("{0}")]
    Core(#[from] slimllm_core::Error),

    /// The model list (`audio_models.toml`) is damaged or contradicts itself.
    #[error("model list: {0}")]
    Manifest(String),

    /// PyTorch pickle files can run code when loaded; Audio only loads converted files.
    #[error(
        "'{}' is a PyTorch pickle file and is never loaded directly. Convert it once with \
         `slimllm audio convert \"{}\"`, then use the converted .safetensors file.",
        .path.display(), .path.display()
    )]
    PickleRefused { path: PathBuf },

    /// A file of a kind the engines do not load.
    #[error("'{}' is not a file Audio loads (only .safetensors, .json, .txt and tokenizer files)", .path.display())]
    UnsupportedFile { path: PathBuf },

    #[error("unknown voice '{0}'")]
    UnknownVoice(String),

    #[error("unknown model '{0}'")]
    UnknownModel(String),

    /// The user pressed Stop or Pause: not a failure.
    #[error("cancelled")]
    Cancelled,

    /// A speech engine failed on one request.
    #[error("speech engine: {0}")]
    Engine(String),
    #[error("download: {0}")]
    Download(String),
    /// The model is gated: the user accepts its terms on Hugging Face and gives a token.
    #[error("{0} needs a Hugging Face sign-in: accept its terms on its page, then give a token")]
    NeedsSignIn(String),
    /// A token was given but the model's terms are not accepted yet.
    #[error(
        "{0} needs its terms accepted: open the model's page on Hugging Face, accept them, then try again"
    )]
    NeedsTerms(String),

    /// Converting a PyTorch file failed.
    #[error("conversion of '{}' failed: {reason}", .path.display())]
    Convert { path: PathBuf, reason: String },

    /// Reading or decoding a user-provided import file failed.
    #[error("import of '{}' failed: {reason}", .path.display())]
    Import { path: PathBuf, reason: String },

    #[error("No finished lines are available to export.")]
    NoExportableLines,

    #[error("line {line_number} WAV could not be read: {reason}")]
    ExportLine { line_number: usize, reason: String },

    #[error(
        "FFmpeg was not found. Set [audio] ffmpeg in the config to its full path, or put ffmpeg on PATH."
    )]
    FfmpegNotFound,

    #[error("FFmpeg exited with an error:\n{stderr}")]
    FfmpegFailed { stderr: String },

    #[error("Cannot write output '{}': {reason}", .path.display())]
    ExportOutput { path: PathBuf, reason: String },

    #[error("Cannot prepare audio for export: {0}")]
    ExportPcm(String),
}

pub type Result<T> = std::result::Result<T, AudioError>;
