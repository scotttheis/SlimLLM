//! `[voice]` settings for speech in and out (Phase 8, the design notes §3).
//!
//! They live in `slimllm-core` because `Config` must parse them while the Voice crate depends on
//! core, not the other way round. Switches changed in the desktop app are stored separately in
//! `gui_settings.json` (`slimllm_voice::VoiceSettings`); this is only the file configuration.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Prefix of `input_device` that feeds a WAV file instead of a microphone (tests, acceptance).
pub const FILE_INPUT_PREFIX: &str = "file:";

/// `[voice]`: unknown keys are errors, like everywhere else in the config.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct VoiceConfig {
    /// Enables Voice CLI and MCP tools. The GUI has its own off-by-default runtime switch.
    pub enabled: bool,
    /// Listening (microphone to text) starts on when Voice is switched on.
    pub listen: bool,
    /// Speaking (text to speech) starts on when Voice is switched on.
    pub speak: bool,
    /// Folder of voice models; `None` means `<data dir>/voice/models`.
    pub models_dir: Option<PathBuf>,
    /// Folder of prepared voice files; `None` means `<data dir>/voice/voices`.
    pub voices_dir: Option<PathBuf>,
    /// The user's own folder of voice recordings (.wav); only ever read.
    pub clips_dir: Option<PathBuf>,
    /// Name of the voice used for speaking.
    pub voice: String,
    /// Listening model id from `voice_models.toml`.
    pub stt_model: String,
    /// Input device name, `file:<path.wav>` to feed a WAV file, or empty for the default.
    pub input_device: String,
    /// Output device name; empty means the default.
    pub output_device: String,
    pub tts_threads: usize,
    pub stt_threads: usize,
    /// Speech probability from which a frame counts as speech.
    pub vad_threshold: f32,
    /// Silence that ends an utterance.
    pub silence_ms: u32,
    /// Shorter utterances are ignored.
    pub min_speech_ms: u32,
    /// An utterance is cut at this length.
    pub max_utterance_secs: u32,
    /// The microphone stays muted this long after speech ends (echo guard).
    pub resume_after_ms: u32,
    /// Send what was heard at once; otherwise put it in the input box.
    pub auto_send: bool,
    /// Longer replies are only read up to this many characters.
    pub max_speak_chars: usize,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            listen: true,
            speak: true,
            models_dir: None,
            voices_dir: None,
            clips_dir: None,
            voice: "alba".into(),
            stt_model: "moonshine-base-en".into(),
            input_device: String::new(),
            output_device: String::new(),
            tts_threads: 2,
            stt_threads: 2,
            vad_threshold: 0.5,
            silence_ms: 700,
            min_speech_ms: 250,
            max_utterance_secs: 30,
            resume_after_ms: 300,
            auto_send: true,
            max_speak_chars: 4000,
        }
    }
}

impl VoiceConfig {
    /// Rejects values that cannot work, with a message naming the key.
    pub fn validate(&self) -> Result<()> {
        for (key, path) in [
            ("models_dir", &self.models_dir),
            ("voices_dir", &self.voices_dir),
            ("clips_dir", &self.clips_dir),
        ] {
            if path.as_ref().is_some_and(|p| p.as_os_str().is_empty()) {
                return Err(bad(format!(
                    "[voice] {key} is empty; remove the line to use the default folder"
                )));
            }
        }
        check_range("tts_threads", self.tts_threads, 1..=32)?;
        check_range("stt_threads", self.stt_threads, 1..=32)?;
        check_range("silence_ms", self.silence_ms, 100..=5000)?;
        check_range("min_speech_ms", self.min_speech_ms, 50..=5000)?;
        check_range("max_utterance_secs", self.max_utterance_secs, 2..=60)?;
        check_range("resume_after_ms", self.resume_after_ms, 0..=5000)?;
        check_range("max_speak_chars", self.max_speak_chars, 100..=20_000)?;
        if !(self.vad_threshold > 0.0 && self.vad_threshold < 1.0) {
            return Err(bad(format!(
                "[voice] vad_threshold = {} is out of range; use a number above 0 and below 1",
                self.vad_threshold
            )));
        }
        if self.voice.trim().is_empty() || self.voice.contains(['/', '\\', '\n', '\r', '\0']) {
            return Err(bad(
                "[voice] voice must be a voice name, not a path or empty".into(),
            ));
        }
        if self.stt_model.trim().is_empty() {
            return Err(bad("[voice] stt_model must not be empty".into()));
        }
        for (key, value) in [
            ("input_device", &self.input_device),
            ("output_device", &self.output_device),
        ] {
            if value.contains(['\n', '\r', '\0']) {
                return Err(bad(format!("[voice] {key} must be one device name")));
            }
        }
        if self.input_file().is_some_and(str::is_empty) {
            return Err(bad(format!(
                "[voice] input_device = \"{FILE_INPUT_PREFIX}\" needs a path after the colon"
            )));
        }
        Ok(())
    }

    /// The WAV path when `input_device` is `file:<path>`.
    #[must_use]
    pub fn input_file(&self) -> Option<&str> {
        self.input_device.strip_prefix(FILE_INPUT_PREFIX)
    }

    /// Models folder: the config value, else `<install_dir>/voice/models`.
    #[must_use]
    pub fn resolve_models_dir(&self, install_dir: &Path) -> PathBuf {
        resolve(&self.models_dir, install_dir, "models")
    }

    /// Prepared voices folder: the config value, else `<data_dir>/voice/voices`.
    #[must_use]
    pub fn resolve_voices_dir(&self, data_dir: &Path) -> PathBuf {
        resolve(&self.voices_dir, data_dir, "voices")
    }
}

/// Records `folder` as `[voice] clips_dir` in the configuration file.
pub fn remember_clips_dir(config_path: &Path, folder: &Path) -> Result<()> {
    crate::images_config::write_folder(config_path, "voice", "clips_dir", folder, true)
}

fn bad(message: String) -> Error {
    Error::Message(message)
}

fn check_range<T>(key: &str, value: T, range: std::ops::RangeInclusive<T>) -> Result<()>
where
    T: PartialOrd + std::fmt::Display + Copy,
{
    if range.contains(&value) {
        Ok(())
    } else {
        Err(bad(format!(
            "[voice] {key} = {value} is out of range; use {} to {}",
            range.start(),
            range.end()
        )))
    }
}

fn resolve(configured: &Option<PathBuf>, data_dir: &Path, leaf: &str) -> PathBuf {
    configured
        .clone()
        .unwrap_or_else(|| data_dir.join("voice").join(leaf))
}

#[cfg(test)]
#[path = "voice_config_tests.rs"]
mod tests;
