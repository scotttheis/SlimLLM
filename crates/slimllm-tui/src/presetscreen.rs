//! System prompts screen (Ctrl-P, task 5.6): choose one for the current chat, and add, edit
//! or delete them. Edits go to `chat_presets.json` through the event loop.

use crossterm::event::KeyCode;
use slimllm_core::presets::SystemPrompt;

use crate::app::{Action, App};
use crate::keys::{self, Command, Context};

#[derive(Debug, Default)]
pub struct PresetScreen {
    /// Row 0 is "(none)"; row `n` is item `n - 1`.
    pub selected: usize,
    pub form: Option<Form>,
    pub confirm_delete: bool,
    pub error: Option<String>,
}

/// Edit form: one text field per setting.
#[derive(Debug)]
pub struct Form {
    pub fields: Vec<(&'static str, String)>,
    pub field: usize,
    /// Index of the edited item; `None` for a new one.
    pub editing: Option<usize>,
}

const PROMPT_FIELDS: [&str; 3] = ["name", "description", "prompt"];

impl App {
    pub(crate) fn preset_key(&mut self, code: KeyCode, ctrl: bool) -> Action {
        let Some(screen) = self.preset_screen.as_mut() else {
            return Action::None;
        };
        let context = match (&screen.form, screen.confirm_delete) {
            (Some(_), _) => Context::Form,
            (None, true) => Context::Confirm,
            (None, false) => Context::Presets,
        };
        let command = keys::command(context, code, ctrl);
        if command == Some(Command::StopOrQuit) {
            return self.stop_or_quit();
        }
        if let Some(form) = screen.form.as_mut() {
            let count = form.fields.len();
            match (command, code) {
                (Some(Command::Close), _) => screen.form = None,
                (Some(Command::Up), _) => form.field = (form.field + count - 1) % count,
                (Some(Command::Down), _) => form.field = (form.field + 1) % count,
                (Some(Command::DeleteBack), _) => drop(form.fields[form.field].1.pop()),
                (Some(Command::Save), _) => return self.save_form(),
                (None, KeyCode::Char(c)) if !ctrl => form.fields[form.field].1.push(c),
                _ => {}
            }
            return Action::None;
        }
        let rows = 1 + self.presets.system_prompts.len();
        let item = screen.selected.checked_sub(1);
        if std::mem::take(&mut screen.confirm_delete) {
            if let (Some(Command::Yes), Some(index)) = (command, item) {
                self.presets.system_prompts.remove(index);
                screen.selected -= 1;
                return Action::SavePresets;
            }
            return Action::None;
        }
        match command {
            Some(Command::Close) => self.preset_screen = None,
            Some(Command::Up) => screen.selected = screen.selected.saturating_sub(1),
            Some(Command::Down) if screen.selected + 1 < rows => screen.selected += 1,
            Some(Command::Delete) if item.is_some() => screen.confirm_delete = true,
            Some(Command::New) => screen.form = Some(new_form(None, &[])),
            Some(Command::Edit) => {
                if let Some(index) = item {
                    let values = prompt_values(&self.presets.system_prompts[index]);
                    screen.form = Some(new_form(Some(index), &values));
                }
            }
            Some(Command::Choose) => {
                self.preset_screen = None;
                self.chat.system_prompt =
                    item.map(|i| self.presets.system_prompts[i].prompt.clone());
                self.dirty = true;
            }
            _ => {}
        }
        Action::None
    }

    /// Validates the form into the preset file; the loop then writes the file.
    fn save_form(&mut self) -> Action {
        let Some(screen) = self.preset_screen.as_mut() else {
            return Action::None;
        };
        let Some(form) = screen.form.as_ref() else {
            return Action::None;
        };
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
        if error.is_some() {
            screen.error = error;
            return Action::None;
        }
        let prompt = SystemPrompt {
            name,
            description: values[1].to_owned(),
            prompt: values[2].to_owned(),
        };
        let editing = form.editing;
        screen.form = None;
        screen.error = None;
        match editing {
            Some(i) => self.presets.system_prompts[i] = prompt,
            None => self.presets.system_prompts.push(prompt),
        }
        Action::SavePresets
    }
}

fn new_form(editing: Option<usize>, values: &[String]) -> Form {
    let fields = PROMPT_FIELDS
        .iter()
        .enumerate()
        .map(|(i, label)| (*label, values.get(i).cloned().unwrap_or_default()))
        .collect();
    Form {
        fields,
        field: 0,
        editing,
    }
}

fn prompt_values(p: &SystemPrompt) -> Vec<String> {
    vec![p.name.clone(), p.description.clone(), p.prompt.clone()]
}

#[cfg(test)]
#[path = "presetscreen_tests.rs"]
mod tests;
