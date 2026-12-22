//! Named system prompts ("personalities") for the chat clients, kept together in one
//! versioned JSON file (`chat_presets.json` in the data dir):
//!
//! ```json
//! {"format_version": 1,
//!  "system_prompts": [{"name": "assistant", "description": "Helpful and brief",
//!                      "prompt": "You are a helpful assistant. Answer briefly."}]}
//! ```
//!
//! Files from before 2026-12-21 may also hold `presets` (sampler presets, removed since);
//! that list is ignored and goes away at the next save.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::chats::write_atomic;
use crate::{Error, Result};

pub const PRESETS_FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresetFile {
    pub format_version: u32,
    #[serde(default)]
    pub system_prompts: Vec<SystemPrompt>,
}

/// A named persona ("character card"): the text becomes the chat's system message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemPrompt {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub prompt: String,
}

impl Default for PresetFile {
    /// Starting set used until the user saves their own file.
    fn default() -> Self {
        Self {
            format_version: PRESETS_FORMAT_VERSION,
            system_prompts: vec![SystemPrompt {
                name: "assistant".into(),
                description: "Helpful and brief".into(),
                prompt: "You are a helpful assistant. Answer clearly and briefly.".into(),
            }],
        }
    }
}

impl PresetFile {
    /// Reads the file; a missing file gives the built-in defaults.
    pub fn load(path: &Path) -> Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(Error::Message(format!(
                    "cannot read presets '{}': {error}",
                    path.display()
                )));
            }
        };
        let file: Self = serde_json::from_str(&text).map_err(|error| {
            Error::Message(format!("cannot read presets '{}': {error}", path.display()))
        })?;
        if file.format_version > PRESETS_FORMAT_VERSION {
            return Err(Error::Message(format!(
                "presets '{}' have format_version {}; this SlimLLM reads up to \
                 {PRESETS_FORMAT_VERSION}",
                path.display(),
                file.format_version
            )));
        }
        Ok(file)
    }

    /// Writes the file atomically, creating its folder if needed.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|error| {
                Error::Message(format!("cannot create '{}': {error}", dir.display()))
            })?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| Error::Message(format!("cannot encode presets: {error}")))?;
        write_atomic(path, &text)
    }

    #[must_use]
    pub fn system_prompt(&self, name: &str) -> Option<&SystemPrompt> {
        self.system_prompts.iter().find(|p| p.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_defaults_and_saving_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("sub").join("chat_presets.json");
        let mut file = PresetFile::load(&path).unwrap();
        assert!(file.system_prompt("assistant").is_some());
        file.system_prompts.push(SystemPrompt {
            name: "pirate".into(),
            description: String::new(),
            prompt: "Arr.".into(),
        });
        file.save(&path).unwrap();
        assert_eq!(PresetFile::load(&path).unwrap(), file);
    }

    #[test]
    fn old_sampler_presets_are_ignored_and_gone_after_saving() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("p.json");
        fs::write(
            &path,
            r#"{"format_version":1,"presets":[{"name":"x","temperature":1.0}],
                "system_prompts":[{"name":"mine","prompt":"Be brief."}]}"#,
        )
        .unwrap();
        let file = PresetFile::load(&path).unwrap();
        assert!(file.system_prompt("mine").is_some());
        file.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("\"presets\""));
    }

    #[test]
    fn bad_files_are_clear_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("p.json");
        fs::write(
            &path,
            r#"{"format_version":1,"system_prompts":[{"name":"x","prompt":"y","temp":1}]}"#,
        )
        .unwrap();
        let error = PresetFile::load(&path).unwrap_err().to_string();
        assert!(error.contains("unknown field `temp`"), "{error}");
        fs::write(&path, r#"{"format_version":7}"#).unwrap();
        let error = PresetFile::load(&path).unwrap_err().to_string();
        assert!(error.contains("format_version 7"), "{error}");
    }
}
