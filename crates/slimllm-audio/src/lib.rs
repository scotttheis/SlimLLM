//! The Audio tool's engine side (Phase 9, the design notes): speech-engine interfaces, the
//! model list, and the one-off conversion of PyTorch files to safetensors.
//!
//! It never depends on the GUI. Everything that needs candle is behind the `candle` feature,
//! so a build with `--no-default-features` carries none of it.

pub mod book;
mod book_recovery;
mod book_store;
#[cfg(test)]
#[path = "book_tests.rs"]
mod book_tests;
pub mod builtin;
#[cfg(feature = "candle")]
pub mod convert;
pub mod download;
pub mod dsp;
#[cfg(test)]
#[path = "dsp_tests.rs"]
mod dsp_tests;
#[cfg(feature = "candle")]
pub mod engines;
pub mod error;
pub mod export;
pub mod fakes;
pub mod hf_token;
pub mod hub;
pub mod import_epub;
#[cfg(test)]
#[path = "import_epub_tests.rs"]
mod import_epub_tests;
pub mod import_txt;
#[cfg(test)]
#[path = "import_txt_tests.rs"]
mod import_txt_tests;
pub mod install;
pub mod lease;
pub mod manifest;
mod manifest_hash;
pub mod model_files;
pub mod narrators;
mod narrators_edit;
mod narrators_import;
mod narrators_io;
#[cfg(test)]
#[path = "narrators_tests.rs"]
mod narrators_tests;
pub mod own_models;
pub mod paste;
#[cfg(test)]
#[path = "paste_tests.rs"]
mod paste_tests;
pub mod session;
mod session_narrator;
#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;
pub mod split;
#[cfg(test)]
#[path = "split_tests.rs"]
mod split_tests;
pub mod traits;
pub mod wavio;
pub mod words;
#[cfg(test)]
#[path = "words_tests.rs"]
mod words_tests;
pub mod worker;
mod worker_execute;
mod worker_finalize;
#[cfg(test)]
#[path = "worker_guard_tests.rs"]
mod worker_guard_tests;
mod worker_job;
#[cfg(test)]
#[path = "worker_live_tests.rs"]
mod worker_live_tests;
mod worker_plan;
mod worker_run;
#[cfg(test)]
#[path = "worker_tests.rs"]
mod worker_tests;

pub use error::{AudioError, Result};
pub use manifest_hash::sha256_file;
pub use slimllm_core::audio_config::{AudioConfig, AudioDevice, ExportFormat};
pub use traits::{
    Cancel, Device, EngineFactory, EngineInfo, ModelEntry, SpeakRequest, SpeechEngine, VoiceRef,
};
