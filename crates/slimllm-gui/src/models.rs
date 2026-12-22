//! Model picker state (task 8.4): the router's model list, choosing a model, and following
//! its loading status.

use slimllm_core::engine::ModelEntry;

use crate::state::{Action, GuiState, Role};

/// Which of Load and Unload is the next step (it gets the accent outline).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextStep {
    Load,
    Unload,
}

/// The router's model list as last fetched.
#[derive(Debug, Default)]
pub struct ModelList {
    pub models: Vec<ModelEntry>,
    pub error: Option<String>,
    /// A fetch is running.
    pub fetching: bool,
    /// The running fetch is the window's own quiet poll (every few seconds), so nothing
    /// shows it. Showing it made the window redraw a spinner for two seconds of every five
    /// while the engine was off (a refused connection takes ~2 s on Windows).
    pub background: bool,
    /// A load or unload request is on its way.
    pub op_running: bool,
    /// Keep an explicit selection until the router confirms it is loaded.
    pub(crate) keep_selection: bool,
    /// Why the last load or unload failed, in plain words.
    pub op_error: Option<String>,
    /// The models folder is being changed (dialog open or engine restarting).
    pub folder_busy: bool,
    /// What the last folder change did.
    pub folder_note: Option<String>,
    /// The model the last Unload freed: Load is not outlined for it until a model is chosen.
    pub(crate) just_unloaded: Option<String>,
    /// The hub entry whose download Stop ended; Load continues it.
    pub(crate) get_stopped: Option<String>,
}

impl ModelList {
    /// A fetch the user should see is running (not the window's quiet poll).
    pub fn fetch_shown(&self) -> bool {
        self.fetching && !self.background
    }
}

impl GuiState {
    /// Sets the model for the next requests; the router loads it then.
    pub fn choose_model(&mut self, id: &str) {
        self.model_list.keep_selection = true;
        self.model_list.just_unloaded = None;
        if self.settings.model.as_deref() == Some(id) {
            return;
        }
        self.model_list.op_error = None;
        let status = self
            .model_list
            .models
            .iter()
            .find(|m| m.id == id)
            .and_then(|m| m.status.clone());
        let note = match status.as_deref() {
            Some("loaded") => "it is loaded",
            Some("loading") => "it is loading",
            _ if self.not_downloaded(id).is_some() => "not downloaded yet; press Load",
            _ => "the server loads it with the next message",
        };
        #[cfg(feature = "voice")]
        self.voice_stop_speaking();
        self.push(Role::Info, format!("Model: {id} ({note})."));
        self.settings.model = Some(id.to_owned());
        self.model_status = status;
    }

    /// Why the chosen model cannot be loaded now (shown on the disabled button), or `None`.
    pub fn load_blocked(&self) -> Option<&'static str> {
        if self.settings.model.is_none() {
            return Some("Choose a model first.");
        }
        if self.model_list.op_running || self.engine_busy() {
            return Some("Please wait, the engine is busy with a request.");
        }
        if self.setup.chat_engine_needs_setup() {
            return Some("Set up the Chat engine first.");
        }
        match self.model_status.as_deref() {
            Some("loaded") => Some("The model is already loaded."),
            Some("loading") => Some("The model is loading."),
            _ => None,
        }
    }

    /// Hover text for Load, including the current Audio lease owner when present.
    pub fn load_blocked_reason(&self) -> Option<String> {
        // Downloading needs no graphics card, so Audio's lease does not matter for it.
        if let Some(blocked) = self.get_blocked() {
            return blocked.map(str::to_owned);
        }
        #[cfg(feature = "audio")]
        if let Some(reason) = self.audio.chat_lease_reason() {
            return Some(reason);
        }
        self.load_blocked().map(str::to_owned)
    }

    /// Why Unload cannot run now, or `None`.
    pub fn unload_blocked(&self) -> Option<&'static str> {
        if self.model_list.op_running {
            return Some("Please wait, the engine is busy with a request.");
        }
        if self.streaming.is_some() {
            return Some("An answer is being written. Stop it first.");
        }
        if self.unload_target().is_none() {
            return Some("The model is not loaded.");
        }
        None
    }

    /// What Unload frees: the chosen model if it is in memory, otherwise the model that is,
    /// whatever the picker shows.
    pub fn unload_target(&self) -> Option<String> {
        if let Some(chosen) = &self.settings.model
            && is_active(self.model_status.as_deref())
        {
            return Some(chosen.clone());
        }
        self.model_list
            .models
            .iter()
            .find(|m| is_active(m.status.as_deref()))
            .map(|m| m.id.clone())
    }

    /// The button to press next, outlined in the accent: Unload while a model is in memory
    /// (the chosen one or another), Load once the chosen model can load, nothing while the
    /// chosen model is loading.
    pub fn next_step(&self) -> Option<NextStep> {
        self.settings.model.as_ref()?;
        if self.stoppable_get().is_some() {
            return None;
        }
        if self.model_list.op_running || self.model_status.as_deref() == Some("loading") {
            return None;
        }
        if self.unload_target().is_some() {
            return self.unload_blocked().is_none().then_some(NextStep::Unload);
        }
        if self.model_list.just_unloaded == self.settings.model {
            return None;
        }
        self.load_blocked_reason()
            .is_none()
            .then_some(NextStep::Load)
    }

    /// The Load button: ask the router to load the chosen model, or download it first.
    pub fn request_load(&mut self) -> Option<Action> {
        if let Some(blocked) = self.get_blocked() {
            return match blocked {
                Some(_) => None,
                None => self.request_get(),
            };
        }
        if self.load_blocked().is_some() {
            return None;
        }
        #[cfg(feature = "audio")]
        if self.audio.lease.is_some() {
            return None;
        }
        let model = self.settings.model.clone()?;
        self.model_list.keep_selection = true;
        self.model_list.just_unloaded = None;
        self.model_list.op_running = true;
        self.model_list.op_error = None;
        Some(Action::LoadModel(model))
    }

    #[cfg(feature = "audio")]
    pub fn request_reload_chat_model(&mut self, id: &str) -> Option<Action> {
        if self.audio.lease.is_some() || self.audio.busy || self.streaming.is_some() {
            return None;
        }
        self.settings.model = Some(id.to_owned());
        self.model_status = self
            .model_list
            .models
            .iter()
            .find(|model| model.id == id)
            .and_then(|model| model.status.clone());
        self.request_load()
    }

    /// The Unload button.
    pub fn request_unload(&mut self) -> Option<Action> {
        if self.unload_blocked().is_some() {
            return None;
        }
        let model = self.unload_target()?;
        self.model_list.op_running = true;
        self.model_list.op_error = None;
        Some(Action::UnloadModel(model))
    }

    pub(crate) fn on_model_op(
        &mut self,
        load: bool,
        model: &str,
        result: std::result::Result<(), String>,
    ) {
        self.model_list.op_running = false;
        match result {
            // The router answered at once; the list that follows shows the real state.
            Ok(()) => {
                let status = if load { "loading" } else { "unloaded" };
                if let Some(entry) = self.model_list.models.iter_mut().find(|m| m.id == model) {
                    entry.status = Some(status.into());
                }
                if self.settings.model.as_deref() == Some(model) {
                    self.model_status = Some(status.into());
                }
                self.model_list.just_unloaded = (!load).then(|| model.to_owned());
            }
            Err(error) => {
                let what = if load { "load" } else { "unload" };
                self.model_list.op_error = Some(format!("Could not {what} the model: {error}"));
            }
        }
    }

    /// The engine is being started or restarted, so nothing else may restart it now.
    pub fn engine_busy(&self) -> bool {
        self.model_list.folder_busy || self.engine.starting
    }

    /// The "Models folder..." button.
    pub fn request_models_folder(&mut self) -> Option<Action> {
        if !self.can_change_models_folder || self.engine_busy() {
            return None;
        }
        self.model_list.folder_busy = true;
        self.model_list.op_error = None;
        self.model_list.folder_note = None;
        Some(Action::PickModelsFolder)
    }

    /// The Length / Smart buttons.
    pub fn request_load_mode(&mut self, mode: slimllm_core::config::LoadMode) -> Option<Action> {
        if !self.can_set_load_mode || self.engine_busy() {
            return None;
        }
        self.model_list.folder_busy = true;
        self.model_list.op_error = None;
        self.model_list.folder_note = None;
        Some(Action::SetLoadMode(mode, self.settings.model.clone()))
    }

    pub(crate) fn on_models_folder(&mut self, result: std::result::Result<Option<String>, String>) {
        self.model_list.folder_busy = false;
        match result {
            Ok(note) => self.model_list.folder_note = note,
            Err(error) => {
                self.hub.load_when_done = None;
                self.model_list.op_error = Some(format!("Could not refresh the models: {error}"));
            }
        }
    }

    /// The router's last reported status of the chosen model, if the list has it.
    pub(crate) fn listed_status(&self) -> Option<String> {
        let chosen = self.settings.model.as_deref()?;
        self.model_list
            .models
            .iter()
            .find(|m| m.id == chosen)
            .and_then(|m| m.status.clone())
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

    /// A remembered choice that differs from the engine's name only in capitals is that
    /// model: the engine only answers to its own spelling.
    fn adopt_listed_spelling(&mut self) {
        let Some(chosen) = &self.settings.model else {
            return;
        };
        let models = &self.model_list.models;
        if models.iter().any(|m| &m.id == chosen) {
            return;
        }
        if let Some(listed) = models.iter().find(|m| m.id.eq_ignore_ascii_case(chosen)) {
            self.settings.model = Some(listed.id.clone());
        }
    }

    pub(crate) fn on_models(&mut self, result: std::result::Result<Vec<ModelEntry>, String>) {
        self.model_list.fetching = false;
        self.model_list.background = false;
        match result {
            Ok(models) => {
                self.model_list.models = models;
                self.model_list.error = None;
                self.adopt_listed_spelling();
                let selected_status = self.listed_status();
                if selected_status.as_deref() == Some("loaded") {
                    self.model_list.keep_selection = false;
                } else if !self.model_list.keep_selection
                    && !self.model_list.op_running
                    && self.streaming.is_none()
                    && let Some(loaded) = self.model_list.models.iter().find(|m| is_loaded(m))
                {
                    self.settings.model = Some(loaded.id.clone());
                }
                let status = self.listed_status();
                if status.as_deref() == Some("loaded")
                    && self.model_status.as_deref() != Some("loaded")
                {
                    self.model_list.op_error = None;
                }
                self.model_status = status;
            }
            Err(error) => self.model_list.error = Some(error),
        }
    }
}

pub(crate) fn is_loaded(model: &ModelEntry) -> bool {
    model.status.as_deref() == Some("loaded")
}

pub(crate) fn is_active(status: Option<&str>) -> bool {
    matches!(status, Some("loaded" | "loading" | "sleeping"))
}

/// Short label for the picker: id and status. The picker shows size on its second line.
pub fn label(model: &ModelEntry) -> String {
    let mut text = model.id.clone();
    if let Some(status) = &model.status {
        text.push_str(&format!("  ({status})"));
    }
    text
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
