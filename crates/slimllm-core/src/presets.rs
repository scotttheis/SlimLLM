//! Named sampler presets and system prompts for the chat clients (task 5.6), kept together
//! in one versioned JSON file (`chat_presets.json` in the data dir):
//!
//! ```json
//! {"format_version": 1,
//!  "presets": [{"name": "precise", "temperature": 0.2, "top_p": 0.9, "stop": []}],
//!  "system_prompts": [{"name": "assistant", "description": "Helpful and brief",
//!                      "prompt": "You are a helpful assistant. Answer briefly."}]}
//! ```
//!
//! Unset sampler fields are left out of requests, so llama-server's own defaults apply.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::chats::write_atomic;
use crate::{Error, Result};

pub const PRESETS_FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresetFile {
    pub format_version: u32,
    #[serde(default)]
    pub presets: Vec<Preset>,
    #[serde(default)]
    pub system_prompts: Vec<SystemPrompt>,
}

/// Sampler settings sent with each request (OpenAI and llama-server field names).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_penalty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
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

impl Preset {
    /// Request body fields for the set values only.
    pub fn params(&self) -> Map<String, Value> {
        let mut params = Map::new();
        let mut put = |key: &str, value: Option<Value>| {
            if let Some(value) = value {
                params.insert(key.to_owned(), value);
            }
        };
        put("temperature", self.temperature.map(Value::from));
        put("top_p", self.top_p.map(Value::from));
        put("top_k", self.top_k.map(Value::from));
        put("min_p", self.min_p.map(Value::from));
        put("repeat_penalty", self.repeat_penalty.map(Value::from));
        put("max_tokens", self.max_tokens.map(Value::from));
        put("seed", self.seed.map(Value::from));
        put("stop", (!self.stop.is_empty()).then(|| json!(self.stop)));
        params
    }
}

impl Default for PresetFile {
    /// Starting set used until the user saves their own file.
    fn default() -> Self {
        let preset = |name: &str, temperature: f64, top_p: f64| Preset {
            name: name.into(),
            temperature: Some(temperature),
            top_p: Some(top_p),
            ..Preset::default()
        };
        Self {
            format_version: PRESETS_FORMAT_VERSION,
            presets: vec![
                preset("balanced", 0.7, 0.9),
                preset("precise", 0.2, 0.9),
                preset("creative", 1.0, 0.95),
            ],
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
    pub fn preset(&self, name: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.name == name)
    }

    #[must_use]
    pub fn system_prompt(&self, name: &str) -> Option<&SystemPrompt> {
        self.system_prompts.iter().find(|p| p.name == name)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn missing_file_gives_defaults_and_saving_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("sub").join("chat_presets.json");
        let mut file = PresetFile::load(&path).unwrap();
        assert!(file.preset("precise").is_some());
        assert!(file.system_prompt("assistant").is_some());
        file.presets.push(Preset {
            name: "full".into(),
            temperature: Some(0.5),
            top_p: Some(0.8),
            top_k: Some(40),
            min_p: Some(0.05),
            repeat_penalty: Some(1.1),
            max_tokens: Some(256),
            seed: Some(-1),
            stop: vec!["</s>".into()],
        });
        file.save(&path).unwrap();
        assert_eq!(PresetFile::load(&path).unwrap(), file);
    }

    #[test]
    fn only_set_fields_become_request_params() {
        let preset = Preset {
            name: "p".into(),
            temperature: Some(0.25),
            max_tokens: Some(64),
            stop: vec!["END".into()],
            ..Preset::default()
        };
        assert_eq!(
            Value::Object(preset.params()),
            json!({"temperature": 0.25, "max_tokens": 64, "stop": ["END"]})
        );
        assert!(Preset::default().params().is_empty());
    }

    #[test]
    fn bad_files_are_clear_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("p.json");
        fs::write(
            &path,
            r#"{"format_version":1,"presets":[{"name":"x","temp":1}]}"#,
        )
        .unwrap();
        let error = PresetFile::load(&path).unwrap_err().to_string();
        assert!(error.contains("unknown field `temp`"), "{error}");
        fs::write(&path, r#"{"format_version":7}"#).unwrap();
        let error = PresetFile::load(&path).unwrap_err().to_string();
        assert!(error.contains("format_version 7"), "{error}");
    }
}
