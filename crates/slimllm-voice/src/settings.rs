//! The switches the desktop app remembers (stored in `gui_settings.json`). This crate only
//! defines the plain struct; the GUI owns reading and writing it (the design notes §3).

use serde::{Deserialize, Serialize};

/// What the user chose in the Voice section. Unknown fields are ignored so an older or newer
/// settings file never stops the app from starting.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct VoiceSettings {
    /// The Voice switch itself.
    pub on: bool,
    pub listen: bool,
    pub speak: bool,
    /// Voice name chosen in the picker; empty means the configured `[voice] voice`.
    pub voice: String,
    pub auto_send: bool,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            on: false,
            listen: true,
            speak: true,
            voice: String::new(),
            auto_send: true,
        }
    }
}

impl VoiceSettings {
    /// Starting values taken from the `[voice]` configuration.
    #[must_use]
    pub fn from_config(config: &slimllm_core::voice_config::VoiceConfig) -> Self {
        Self {
            on: false,
            listen: config.listen,
            speak: config.speak,
            voice: String::new(),
            auto_send: config.auto_send,
        }
    }

    /// The voice to speak with: the picker's choice, else the configured one.
    #[must_use]
    pub fn effective_voice<'a>(
        &'a self,
        config: &'a slimllm_core::voice_config::VoiceConfig,
    ) -> &'a str {
        if self.voice.trim().is_empty() {
            &config.voice
        } else {
            &self.voice
        }
    }
}
