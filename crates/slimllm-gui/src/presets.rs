//! Personalities (system prompts) in the GUI (task 8.6), over `chat_presets.json`
//! (`slimllm-core::presets`, shared with the TUI). The chat stores the text, as the TUI does.

use slimllm_core::presets::SystemPrompt;

use crate::state::{Action, GuiState};

/// The personality editor.
#[derive(Debug, Default)]
pub struct PresetWindow {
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
                    format!("{error}; using the built-in personality."),
                );
            }
        }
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

    /// Opens the form for personality `index`, or a new one.
    pub fn edit_item(&mut self, index: Option<usize>) {
        let Some(window) = self.preset_window.as_mut() else {
            return;
        };
        let values = index.map_or_else(Vec::new, |i| {
            let p = &self.presets.system_prompts[i];
            vec![p.name.clone(), p.description.clone(), p.prompt.clone()]
        });
        let fields = PROMPT_FIELDS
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

    /// Checks the form and puts it into the file's contents; the backend then writes the file.
    pub fn save_form(&mut self) -> Option<Action> {
        let window = self.preset_window.as_mut()?;
        let form = window.form.as_ref()?;
        let values: Vec<&str> = form.fields.iter().map(|(_, v)| v.trim()).collect();
        let name = values[0].to_owned();
        let taken = self
            .presets
            .system_prompts
            .iter()
            .position(|p| p.name == name);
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
        let prompt = SystemPrompt {
            name,
            description: values[1].to_owned(),
            prompt: values[2].to_owned(),
        };
        match form.editing {
            Some(i) => self.presets.system_prompts[i] = prompt,
            None => self.presets.system_prompts.push(prompt),
        }
        window.form = None;
        window.error = None;
        Some(Action::SavePresets)
    }

    /// Confirmed delete of personality `index`. The chat keeps its text.
    pub fn delete_item(&mut self, index: usize) -> Option<Action> {
        let window = self.preset_window.as_mut()?;
        window.confirm_delete = None;
        if index >= self.presets.system_prompts.len() {
            return None;
        }
        self.presets.system_prompts.remove(index);
        Some(Action::SavePresets)
    }

    /// Where a file error is shown: in the window when it is open, else the chat.
    pub fn presets_error(&mut self, message: String) {
        match self.preset_window.as_mut() {
            Some(window) => window.error = Some(message),
            None => self.push(crate::state::Role::Info, message),
        }
    }
}

#[cfg(test)]
#[path = "presets_tests.rs"]
mod tests;
