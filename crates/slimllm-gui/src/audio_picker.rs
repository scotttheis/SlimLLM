//! The speech model picker (task 9.18): every known model with what a click does (load,
//! download, sign in), download progress and cancel, the Hugging Face token, and "Add my own
//! model". State only; `audio_picker_view` draws it and the backend does the work.

use slimllm_audio::download::Progress;
use slimllm_audio::install::{Availability, CatalogEntry};
use slimllm_audio::traits::ModelEntry;
use slimllm_core::models::{Availability as HubAvailability, Kind};

use crate::audio_state::AudioAction;
use crate::hub_state::HubAction;
use crate::state::{Action, GuiState};

#[derive(Debug, Default)]
pub struct AudioPickerState {
    pub catalog: Vec<CatalogEntry>,
    /// The model being downloaded and how far it is.
    pub download: Option<(String, Progress)>,
    /// What the user is typing into the token field (never saved until they press Save).
    pub token_input: String,
    pub has_token: bool,
    /// The gated model whose sign-in step is open.
    pub sign_in_for: Option<String>,
    pub message: Option<String>,
    /// An Audio model that should load after its hub Get finishes and the installed list refreshes.
    pub get_after_load: Option<String>,
    pub get_progress_seen: bool,
    pub get_refresh_requested: bool,
    pub get_hf_attention_before: bool,
}

#[derive(Debug)]
pub enum PickerAction {
    Refresh,
    Download(String),
    Cancel,
    SaveToken(String),
    ForgetToken,
    AddOwn,
    OpenPage(String),
}

#[derive(Debug)]
pub enum PickerReply {
    Progress(Progress),
    /// A download, token change or own-model check ended; the lists are fresh.
    Done {
        message: Option<String>,
        needs_sign_in: Option<String>,
        catalog: Vec<CatalogEntry>,
        installed: Vec<ModelEntry>,
        has_token: bool,
    },
}

impl AudioPickerState {
    #[must_use]
    pub fn downloading(&self) -> bool {
        self.download.is_some()
    }

    pub fn on_reply(&mut self, reply: PickerReply) -> Option<Vec<ModelEntry>> {
        match reply {
            PickerReply::Progress(progress) => {
                if let Some((_, current)) = self.download.as_mut() {
                    *current = progress;
                }
                None
            }
            PickerReply::Done {
                message,
                needs_sign_in,
                catalog,
                installed,
                has_token,
            } => {
                self.download = None;
                self.message = message;
                if needs_sign_in.is_some() {
                    self.sign_in_for = needs_sign_in;
                }
                self.catalog = catalog;
                self.has_token = has_token;
                Some(installed)
            }
        }
    }
}

impl GuiState {
    /// Load the selected Audio model, getting it from the hub first when needed.
    pub fn request_audio_load(&mut self) -> Option<Action> {
        if self.audio_gpu_blocked().is_some() {
            return None;
        }
        let id = self.audio.selected_model.clone()?;
        if self.audio.models.iter().any(|model| model.id == id) {
            return self.audio.request_load(&self.model_list);
        }
        if !self.hub.available || self.audio.load_blocked().is_some() {
            return None;
        }
        let entry = self
            .hub
            .entries
            .iter()
            .find(|entry| entry.kind == Kind::Audio && entry.id == id)?;
        match entry.availability.clone() {
            HubAvailability::NeedsSignIn => {
                self.clear_audio_get();
                self.hub.hf.attention = !self.hub.hf.connected;
                self.hf_dialog = true;
                None
            }
            HubAvailability::Download { .. } | HubAvailability::NeedsTerms { .. } => {
                self.audio.picker.get_after_load = Some(id.clone());
                self.audio.picker.get_progress_seen = false;
                self.audio.picker.get_refresh_requested = false;
                self.audio.picker.get_hf_attention_before = self.hub.hf.attention;
                self.hub.last_error = None;
                Some(Action::Hub(HubAction::Get(id)))
            }
            HubAvailability::Downloading { .. } => {
                self.audio.picker.get_after_load = Some(id);
                self.audio.picker.get_progress_seen = false;
                self.audio.picker.get_refresh_requested = false;
                self.audio.picker.get_hf_attention_before = self.hub.hf.attention;
                None
            }
            HubAvailability::Ready => {
                self.audio.picker.get_after_load = Some(id);
                self.audio.picker.get_progress_seen = true;
                self.audio.picker.get_refresh_requested = true;
                self.audio.picker.get_hf_attention_before = self.hub.hf.attention;
                Some(Action::Audio(AudioAction::Picker(PickerAction::Refresh)))
            }
            HubAvailability::Unavailable(_) => None,
        }
    }

    /// Advance a completed Audio Get: refresh Audio's own list, then issue its normal load.
    pub fn advance_audio_get(&mut self) -> Option<Action> {
        let id = self.audio.picker.get_after_load.clone()?;
        if self.audio.selected_model.as_deref() != Some(id.as_str()) {
            self.clear_audio_get();
            return None;
        }
        if self.hub.downloading.contains_key(&id) {
            self.audio.picker.get_progress_seen = true;
            return None;
        }
        if let Some(error) = self.hub.last_error.clone() {
            self.audio.error = Some(error);
            self.clear_audio_get();
            return None;
        }
        if self.hub.hf.attention && !self.audio.picker.get_hf_attention_before {
            self.hf_dialog = true;
            self.clear_audio_get();
            return None;
        }
        if !self.audio.picker.get_progress_seen {
            return None;
        }
        if !self.audio.picker.get_refresh_requested {
            self.audio.picker.get_refresh_requested = true;
            return Some(Action::Audio(AudioAction::Picker(PickerAction::Refresh)));
        }
        if self.audio.models.iter().any(|model| model.id == id)
            && self.audio_gpu_blocked().is_none()
            && self.audio.load_blocked().is_none()
        {
            let action = self.audio.request_load(&self.model_list);
            if action.is_some() || self.audio.confirm_modal.is_some() {
                self.clear_audio_get();
            }
            return action;
        }
        None
    }

    /// Stop the selected Audio model's hub download.
    pub fn request_stop_audio_get(&mut self) -> Option<Action> {
        let id = self.audio.selected_model.clone()?;
        if !self.hub.downloading.contains_key(&id) {
            return None;
        }
        self.clear_audio_get();
        Some(Action::Hub(HubAction::Cancel(id)))
    }

    fn clear_audio_get(&mut self) {
        self.audio.picker.get_after_load = None;
        self.audio.picker.get_progress_seen = false;
        self.audio.picker.get_refresh_requested = false;
        self.audio.picker.get_hf_attention_before = false;
    }

    /// A click on a picker row that is not installed.
    pub fn request_model_download(&mut self, id: &str) -> Option<Action> {
        let picker = &mut self.audio.picker;
        if picker.downloading() {
            picker.message = Some("Wait for the current download to finish or cancel it.".into());
            return None;
        }
        let entry = picker.catalog.iter().find(|e| e.id == id)?;
        match entry.availability {
            Availability::NeedsSignIn => {
                picker.sign_in_for = Some(id.to_owned());
                None
            }
            Availability::Download | Availability::NeedsConvert => {
                picker.message = None;
                picker.download = Some((id.to_owned(), Progress::default()));
                Some(Action::Audio(AudioAction::Picker(PickerAction::Download(
                    id.to_owned(),
                ))))
            }
            Availability::Installed | Availability::Unavailable(_) => None,
        }
    }

    pub fn request_cancel_download(&mut self) -> Option<Action> {
        self.audio
            .picker
            .downloading()
            .then_some(Action::Audio(AudioAction::Picker(PickerAction::Cancel)))
    }

    /// Saves the typed token; the field is cleared at once so it never lingers on screen.
    pub fn request_save_token(&mut self) -> Option<Action> {
        let token = std::mem::take(&mut self.audio.picker.token_input);
        let token = token.trim().to_owned();
        if token.is_empty() {
            self.audio.picker.message = Some("Paste your Hugging Face token first.".into());
            return None;
        }
        Some(Action::Audio(AudioAction::Picker(PickerAction::SaveToken(
            token,
        ))))
    }

    pub fn apply_picker_reply(&mut self, reply: PickerReply) {
        let refreshed_get = self.audio.picker.get_refresh_requested;
        if let Some(installed) = self.audio.picker.on_reply(reply) {
            self.audio.models = installed;
            if self.audio.selected_model.is_none() {
                self.audio.selected_model = self.audio.models.first().map(|m| m.id.clone());
            }
            if refreshed_get
                && self
                    .audio
                    .picker
                    .get_after_load
                    .as_ref()
                    .is_some_and(|id| !self.audio.models.iter().any(|model| &model.id == id))
            {
                self.clear_audio_get();
            }
        }
    }
}

#[cfg(test)]
#[path = "audio_picker_tests.rs"]
mod tests;
