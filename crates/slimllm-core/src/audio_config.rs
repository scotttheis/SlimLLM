//! `[audio]` settings for the Audio tool (Phase 9, the design notes §3.9).
//!
//! The settings live in `slimllm-core` because `Config` must parse them while the Audio
//! crate itself depends on core (for the engine lease), not the other way round.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Where the speech engine runs. `Gpu` takes the GPU lease; `Cpu` never does. As a setting,
/// `Gpu` means the graphics card where there is one: see [`AudioConfig::run_on`].
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AudioDevice {
    #[default]
    Gpu,
    Cpu,
}

/// File format of an exported audiobook.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    #[default]
    Mp3,
    M4b,
}

/// Smallest and largest accepted `max_line_chars`.
pub const MAX_LINE_CHARS_RANGE: std::ops::RangeInclusive<usize> = 40..=2000;

/// `[audio]`: unknown keys are errors, like everywhere else in the config.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct AudioConfig {
    /// Turns the Audio tool off (no switch in the app, no `slimllm audio` work).
    pub enabled: bool,
    /// Folder of speech models; `None` means `<data dir>/audio/models`.
    pub models_dir: Option<PathBuf>,
    /// Folder of narrator voice files; `None` means `<data dir>/audio/voices`.
    pub voices_dir: Option<PathBuf>,
    /// Folder of saved books; `None` means `<data dir>/audio/books`.
    pub books_dir: Option<PathBuf>,
    pub device: AudioDevice,
    /// Ask before loading an Audio model unloads Chat's model.
    pub confirm_unload: bool,
    /// `ffmpeg` program for export; empty means "find it on PATH".
    pub ffmpeg: String,
    pub export_format: ExportFormat,
    /// Lines longer than this are split at sentence boundaries before synthesis.
    pub max_line_chars: usize,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            models_dir: None,
            voices_dir: None,
            books_dir: None,
            device: AudioDevice::Gpu,
            confirm_unload: true,
            ffmpeg: String::new(),
            export_format: ExportFormat::Mp3,
            max_line_chars: 300,
        }
    }
}

impl AudioConfig {
    /// Rejects values that cannot work, with a message naming the key.
    pub fn validate(&self) -> Result<()> {
        if !MAX_LINE_CHARS_RANGE.contains(&self.max_line_chars) {
            return Err(Error::Message(format!(
                "[audio] max_line_chars = {} is out of range; use {} to {}",
                self.max_line_chars,
                MAX_LINE_CHARS_RANGE.start(),
                MAX_LINE_CHARS_RANGE.end()
            )));
        }
        for (key, path) in [
            ("models_dir", &self.models_dir),
            ("voices_dir", &self.voices_dir),
            ("books_dir", &self.books_dir),
        ] {
            if path.as_ref().is_some_and(|p| p.as_os_str().is_empty()) {
                return Err(Error::Message(format!(
                    "[audio] {key} is empty; remove the line to use the default folder"
                )));
            }
        }
        if self.ffmpeg.contains(['\n', '\r', '\0']) {
            return Err(Error::Message(
                "[audio] ffmpeg must be one program name or path".into(),
            ));
        }
        Ok(())
    }

    /// Where to run unless the person chose for this run: the processor on a computer without
    /// a graphics card SlimLLM can use, so that Kokoro speaks there without any setting.
    #[must_use]
    pub fn run_on(&self) -> AudioDevice {
        self.run_on_with(crate::cuda_libs::graphics_card_ready())
    }

    fn run_on_with(&self, graphics_card: bool) -> AudioDevice {
        if graphics_card {
            self.device
        } else {
            AudioDevice::Cpu
        }
    }

    /// Models folder: the config value, else `<install_dir>/audio/models`.
    #[must_use]
    pub fn resolve_models_dir(&self, install_dir: &Path) -> PathBuf {
        resolve(&self.models_dir, install_dir, "models")
    }

    /// Narrator voices folder: the config value, else `<data_dir>/audio/voices`.
    #[must_use]
    pub fn resolve_voices_dir(&self, data_dir: &Path) -> PathBuf {
        resolve(&self.voices_dir, data_dir, "voices")
    }

    /// Saved books folder: the config value, else `<data_dir>/audio/books`.
    #[must_use]
    pub fn resolve_books_dir(&self, data_dir: &Path) -> PathBuf {
        resolve(&self.books_dir, data_dir, "books")
    }
}

fn resolve(configured: &Option<PathBuf>, data_dir: &Path, leaf: &str) -> PathBuf {
    configured
        .clone()
        .unwrap_or_else(|| data_dir.join("audio").join(leaf))
}

#[cfg(test)]
#[path = "audio_config_tests.rs"]
mod tests;
