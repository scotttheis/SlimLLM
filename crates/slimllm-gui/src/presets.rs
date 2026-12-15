//! Presets and system prompts in the GUI (task 8.6), over `chat_presets.json`
//! (`slimllm-core::presets`, shared with the TUI). The chat stores the preset by name and
//! the system prompt as its text, as the TUI does.

use slimllm_core::presets::{Preset, SystemPrompt};

use crate::state::{Action, GuiState};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Presets,
    Prompts,
}

/// The presets window.
#[derive(Debug, Default)]
pub struct PresetWindow {
    pub tab: Tab,
    pub form: Option<Form>,
    pub error: Option<String>,
    /// Item waiting for delete confirmation.
    pub confirm_delete: Option<usize>,
}

/// Fields being edited; `editing` is the item's index, `None` for a new one.
#[derive(Debug)]
pub struct Form {
    pub fields: Vec<(&'static str, String)>,
    pub editing: Option<usize>,
}

pub const PRESET_FIELDS: [&str; 9] = [
    "name",
    "temperature",
    "top_p",
    "top_k",
    "min_p",
    "repeat_penalty",
    "max_tokens",
    "seed",
    "stop (comma separated)",
];
pub const PROMPT_FIELDS: [&str; 3] = ["name", "description", "prompt"];

impl GuiState {
    /// Reads `chat_presets.json` (missing = built-ins); a bad file is reported in the chat
    /// and the built-ins are used, so the app still starts.
    pub fn load_presets(&mut self, path: &std::path::Path) {
        match slimllm_core::presets::PresetFile::load(path) {
            Ok(presets) => self.presets = presets,
            Err(error) => {
                self.presets = Default::default();
                self.push(
                    crate::state::Role::Info,
                    format!("{error}; using the built-in presets."),
                );
            }
        }
    }

    /// Sets the chat's preset (`None` = server defaults).
    pub fn use_preset(&mut self, index: Option<usize>) {
        self.chat.preset = index.map(|i| self.presets.presets[i].name.clone());
        self.dirty = true;
    }

    /// Sets the chat's system prompt text (`None` = no system prompt).
    pub fn use_prompt(&mut self, index: Option<usize>) {
        self.chat.system_prompt = index.map(|i| self.presets.system_prompts[i].prompt.clone());
        self.dirty = true;
    }

    /// Name of the saved prompt whose text the chat uses, or "(custom)" if it was edited.
    pub fn prompt_label(&self) -> String {
        match self.chat.system_prompt.as_deref() {
            None => "(none)".into(),
            Some(text) => self
                .presets
                .system_prompts
                .iter()
                .find(|p| p.prompt == text)
                .map_or_else(|| "(custom)".into(), |p| p.name.clone()),
        }
    }

    /// The chat preset's values as one short line ("temperature 0.2, top_p 0.9"), empty if
    /// none is set.
    pub fn preset_values(&self) -> String {
        self.preset_params()
            .iter()
            .map(|(key, value)| format!("{key} {value}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The first words of the chat's system prompt, for the settings bar.
    pub fn prompt_preview(&self) -> String {
        let text = self.chat.system_prompt.as_deref().unwrap_or("").trim();
        if text.is_empty() {
            return "No personality".into();
        }
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.chars().count() > 90 {
            format!("{}...", flat.chars().take(90).collect::<String>())
        } else {
            flat
        }
    }

    /// Opens the form for item `index` of the current tab, or a new item.
    pub fn edit_item(&mut self, index: Option<usize>) {
        let Some(window) = self.preset_window.as_mut() else {
            return;
        };
        let (labels, values): (&[&'static str], Vec<String>) = match window.tab {
            Tab::Presets => (
                &PRESET_FIELDS,
                index.map_or_else(Vec::new, |i| preset_values(&self.presets.presets[i])),
            ),
            Tab::Prompts => (
                &PROMPT_FIELDS,
                index.map_or_else(Vec::new, |i| {
                    let p = &self.presets.system_prompts[i];
                    vec![p.name.clone(), p.description.clone(), p.prompt.clone()]
                }),
            ),
        };
        let fields = labels
            .iter()
            .enumerate()
            .map(|(i, label)| (*label, values.get(i).cloned().unwrap_or_default()))
            .collect();
        window.form = Some(Form {
            fields,
            editing: index,
        });
        window.error = None;
    }

    /// Checks the form and puts it into the preset file; the backend then writes the file.
    pub fn save_form(&mut self) -> Option<Action> {
        let window = self.preset_window.as_mut()?;
        let form = window.form.as_ref()?;
        let values: Vec<&str> = form.fields.iter().map(|(_, v)| v.trim()).collect();
        let name = values[0].to_owned();
        let taken = match window.tab {
            Tab::Presets => self.presets.presets.iter().position(|p| p.name == name),
            Tab::Prompts => self
                .presets
                .system_prompts
                .iter()
                .position(|p| p.name == name),
        };
        let error = if name.is_empty() {
            Some("The name cannot be empty.".to_owned())
        } else if taken.is_some_and(|i| Some(i) != form.editing) {
            Some(format!("The name '{name}' is already used."))
        } else {
            None
        };
        if let Some(error) = error {
            window.error = Some(error);
            return None;
        }
        let editing = form.editing;
        match window.tab {
            Tab::Presets => {
                let preset = match parse_preset(&values) {
                    Ok(preset) => preset,
                    Err(error) => {
                        window.error = Some(error);
                        return None;
                    }
                };
                // Renaming the chat's preset keeps the chat on it.
                if let Some(old) = editing.map(|i| &self.presets.presets[i].name)
                    && self.chat.preset.as_ref() == Some(old)
                {
                    self.chat.preset = Some(preset.name.clone());
                    self.dirty = true;
                }
                upsert(&mut self.presets.presets, editing, preset);
            }
            Tab::Prompts => {
                let prompt = SystemPrompt {
                    name,
                    description: values[1].to_owned(),
                    prompt: values[2].to_owned(),
                };
                upsert(&mut self.presets.system_prompts, editing, prompt);
            }
        }
        window.form = None;
        window.error = None;
        Some(Action::SavePresets)
    }

    /// Confirmed delete of item `index` of the current tab. The chat keeps its prompt text;
    /// a deleted preset means server defaults.
    pub fn delete_item(&mut self, index: usize) -> Option<Action> {
        let window = self.preset_window.as_mut()?;
        window.confirm_delete = None;
        match window.tab {
            Tab::Presets if index < self.presets.presets.len() => {
                self.presets.presets.remove(index);
            }
            Tab::Prompts if index < self.presets.system_prompts.len() => {
                self.presets.system_prompts.remove(index);
            }
            _ => return None,
        }
        Some(Action::SavePresets)
    }

    /// Where a presets file error is shown: in the window when it is open, else the chat.
    pub fn presets_error(&mut self, message: String) {
        match self.preset_window.as_mut() {
            Some(window) => window.error = Some(message),
            None => self.push(crate::state::Role::Info, message),
        }
    }
}

fn upsert<T>(items: &mut Vec<T>, index: Option<usize>, item: T) {
    match index {
        Some(i) => items[i] = item,
        None => items.push(item),
    }
}

fn preset_values(p: &Preset) -> Vec<String> {
    let show = |v: Option<String>| v.unwrap_or_default();
    vec![
        p.name.clone(),
        show(p.temperature.map(|v| v.to_string())),
        show(p.top_p.map(|v| v.to_string())),
        show(p.top_k.map(|v| v.to_string())),
        show(p.min_p.map(|v| v.to_string())),
        show(p.repeat_penalty.map(|v| v.to_string())),
        show(p.max_tokens.map(|v| v.to_string())),
        show(p.seed.map(|v| v.to_string())),
        p.stop.join(","),
    ]
}

/// Parses the preset form; an empty field means "not set".
fn parse_preset(values: &[&str]) -> Result<Preset, String> {
    fn num<T: std::str::FromStr>(label: &str, value: &str) -> Result<Option<T>, String> {
        if value.is_empty() {
            return Ok(None);
        }
        value
            .parse()
            .map(Some)
            .map_err(|_| format!("{label}: '{value}' is not a valid number."))
    }
    Ok(Preset {
        name: values[0].to_owned(),
        temperature: num("temperature", values[1])?,
        top_p: num("top_p", values[2])?,
        top_k: num("top_k", values[3])?,
        min_p: num("min_p", values[4])?,
        repeat_penalty: num("repeat_penalty", values[5])?,
        max_tokens: num("max_tokens", values[6])?,
        seed: num("seed", values[7])?,
        stop: values[8]
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    })
}

#[cfg(test)]
#[path = "presets_tests.rs"]
mod tests;
