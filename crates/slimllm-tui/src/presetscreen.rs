//! Presets and system prompts screen (Ctrl-P, task 5.6): choose them for the current chat,
//! and add, edit or delete them. Edits go to `chat_presets.json` through the event loop.

use crossterm::event::KeyCode;
use slimllm_core::presets::{Preset, SystemPrompt};

use crate::app::{Action, App};
use crate::keys::{self, Command, Context};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Presets,
    Prompts,
}

#[derive(Debug, Default)]
pub struct PresetScreen {
    pub tab: Tab,
    /// Row 0 is "(none)"; row `n` is item `n - 1` of the tab.
    pub selected: usize,
    pub form: Option<Form>,
    pub confirm_delete: bool,
    pub error: Option<String>,
}

/// Edit form: one text field per setting. Empty sampler fields mean "server default".
#[derive(Debug)]
pub struct Form {
    pub fields: Vec<(&'static str, String)>,
    pub field: usize,
    /// Index of the edited item; `None` for a new one.
    pub editing: Option<usize>,
}

const PRESET_FIELDS: [&str; 9] = [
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
        let rows = 1 + match screen.tab {
            Tab::Presets => self.presets.presets.len(),
            Tab::Prompts => self.presets.system_prompts.len(),
        };
        let item = screen.selected.checked_sub(1);
        if std::mem::take(&mut screen.confirm_delete) {
            if let (Some(Command::Yes), Some(index)) = (command, item) {
                match screen.tab {
                    Tab::Presets => drop(self.presets.presets.remove(index)),
                    Tab::Prompts => drop(self.presets.system_prompts.remove(index)),
                }
                screen.selected -= 1;
                return Action::SavePresets;
            }
            return Action::None;
        }
        match command {
            Some(Command::Close) => self.preset_screen = None,
            Some(Command::SwitchTab) => {
                screen.tab = match screen.tab {
                    Tab::Presets => Tab::Prompts,
                    Tab::Prompts => Tab::Presets,
                };
                screen.selected = 0;
            }
            Some(Command::Up) => screen.selected = screen.selected.saturating_sub(1),
            Some(Command::Down) if screen.selected + 1 < rows => screen.selected += 1,
            Some(Command::Delete) if item.is_some() => screen.confirm_delete = true,
            Some(Command::New) => screen.form = Some(new_form(screen.tab, None, &[])),
            Some(Command::Edit) => {
                if let Some(index) = item {
                    let values = match screen.tab {
                        Tab::Presets => preset_values(&self.presets.presets[index]),
                        Tab::Prompts => prompt_values(&self.presets.system_prompts[index]),
                    };
                    screen.form = Some(new_form(screen.tab, Some(index), &values));
                }
            }
            Some(Command::Choose) => {
                let tab = screen.tab;
                self.preset_screen = None;
                self.use_item(tab, item);
            }
            _ => {}
        }
        Action::None
    }

    /// Sets the chosen preset or system prompt (or none) for the current chat.
    fn use_item(&mut self, tab: Tab, item: Option<usize>) {
        match tab {
            Tab::Presets => {
                self.chat.preset = item.map(|i| self.presets.presets[i].name.clone());
            }
            Tab::Prompts => {
                self.chat.system_prompt =
                    item.map(|i| self.presets.system_prompts[i].prompt.clone());
            }
        }
        self.dirty = true;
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
        let taken = match screen.tab {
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
        let result = error.map_or_else(
            || match screen.tab {
                Tab::Presets => parse_preset(&values).map(Item::Preset),
                Tab::Prompts => Ok(Item::Prompt(SystemPrompt {
                    name: name.clone(),
                    description: values[1].to_owned(),
                    prompt: values[2].to_owned(),
                })),
            },
            Err,
        );
        let item = match result {
            Ok(item) => item,
            Err(error) => {
                screen.error = Some(error);
                return Action::None;
            }
        };
        let editing = form.editing;
        screen.form = None;
        screen.error = None;
        match item {
            Item::Preset(preset) => {
                if let Some(old) = editing.map(|i| &self.presets.presets[i].name)
                    && self.chat.preset.as_ref() == Some(old)
                {
                    self.chat.preset = Some(preset.name.clone());
                }
                upsert(&mut self.presets.presets, editing, preset);
            }
            Item::Prompt(prompt) => upsert(&mut self.presets.system_prompts, editing, prompt),
        }
        Action::SavePresets
    }
}

enum Item {
    Preset(Preset),
    Prompt(SystemPrompt),
}

fn upsert<T>(items: &mut Vec<T>, index: Option<usize>, item: T) {
    match index {
        Some(i) => items[i] = item,
        None => items.push(item),
    }
}

fn new_form(tab: Tab, editing: Option<usize>, values: &[String]) -> Form {
    let labels: &[&'static str] = match tab {
        Tab::Presets => &PRESET_FIELDS,
        Tab::Prompts => &PROMPT_FIELDS,
    };
    let fields = labels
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

fn prompt_values(p: &SystemPrompt) -> Vec<String> {
    vec![p.name.clone(), p.description.clone(), p.prompt.clone()]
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
#[path = "presetscreen_tests.rs"]
mod tests;
