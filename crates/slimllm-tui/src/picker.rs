//! Model picker (Ctrl-O): router model list, choosing a model, and following its loading
//! status (task 5.3).

use crossterm::event::KeyCode;
use slimllm_core::engine::ModelEntry;

use crate::app::{Action, App, Role};
use crate::keys::{self, Command, Context};

/// The model picker overlay.
#[derive(Debug, Default)]
pub struct Picker {
    /// `None` while the list is being fetched.
    pub models: Option<Vec<ModelEntry>>,
    pub error: Option<String>,
    pub selected: usize,
}

impl App {
    /// Keys while the model picker is open (see `keys::BINDINGS`, context `Models`).
    pub(crate) fn picker_key(&mut self, code: KeyCode, ctrl: bool) -> Action {
        let Some(picker) = self.picker.as_mut() else {
            return Action::None;
        };
        let count = picker.models.as_ref().map_or(0, Vec::len);
        match keys::command(Context::Models, code, ctrl) {
            Some(Command::StopOrQuit) => return self.stop_or_quit(),
            Some(Command::Close) => self.picker = None,
            Some(Command::Up) => picker.selected = picker.selected.saturating_sub(1),
            Some(Command::Down) if picker.selected + 1 < count => picker.selected += 1,
            Some(Command::Reload) => {
                *picker = Picker::default();
                return Action::FetchModels;
            }
            Some(Command::Choose) => {
                let chosen = picker
                    .models
                    .as_ref()
                    .and_then(|models| models.get(picker.selected))
                    .cloned();
                if let Some(model) = chosen {
                    self.picker = None;
                    self.choose_model(model);
                }
            }
            _ => {}
        }
        Action::None
    }

    /// Sets the model for the next requests; the router loads it then.
    fn choose_model(&mut self, model: ModelEntry) {
        let note = match model.status.as_deref() {
            Some("loaded") => "it is loaded",
            Some("loading") => "it is loading",
            _ => "the server loads it with the next message",
        };
        self.push(Role::Info, format!("Model: {} ({note}).", model.id));
        self.settings.model = Some(model.id);
        self.model_status = model.status;
    }

    /// True while the status bar should follow the router: the chosen model is loading, or
    /// an answer is pending with no text yet (the router may be loading the model).
    pub fn wants_model_status(&self) -> bool {
        let waiting = self.streaming.is_some()
            && self
                .lines
                .last()
                .is_some_and(|l| l.role == Role::Assistant && l.text.is_empty());
        waiting || self.model_status.as_deref() == Some("loading")
    }

    pub(crate) fn on_models(&mut self, result: std::result::Result<Vec<ModelEntry>, String>) {
        if let Ok(models) = &result
            && let Some(chosen) = &self.settings.model
        {
            self.model_status = models
                .iter()
                .find(|m| &m.id == chosen)
                .and_then(|m| m.status.clone());
        }
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        match result {
            Ok(models) => {
                picker.selected = self
                    .settings
                    .model
                    .as_ref()
                    .and_then(|chosen| models.iter().position(|m| &m.id == chosen))
                    .unwrap_or(0);
                picker.models = Some(models);
                picker.error = None;
            }
            Err(error) => {
                picker.models = Some(Vec::new());
                picker.error = Some(error);
            }
        }
    }
}
