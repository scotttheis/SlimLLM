//! State and actions for the Audio shell. Model and lease work is performed by the backend.

use slimllm_audio::traits::{Device, ModelEntry as AudioModelEntry};
use slimllm_core::engine::lease::Lease;

use crate::audio_book::AudioBookState;
use crate::audio_gen::{AudioGenAction, AudioGenReply, AudioGenState};
use crate::audio_guard::{GuardedOperation, blocked_reason};
use crate::audio_narr::{AudioNarratorState, NarratorAction, NarratorReply};
pub use crate::audio_ribbon::AudioRibbonTab;
use crate::audio_saved_books::{AudioSavedBooksState, SavedBookAction, SavedBookReply};
use crate::audio_words::{AudioWordsState, WordAction, WordReply};
use crate::models::ModelList;
use crate::state::{Action, GuiState, Tool};

#[path = "audio_state_replies.rs"]
mod replies;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmUnload {
    pub audio_model: String,
    pub chat_model: String,
    pub dont_ask_again: bool,
}

/// What the speech model is doing right now, so the right bar can say "Loading..." or
/// "Unloading..." (`busy` alone is also set by narrator and word-list work).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelOp {
    Loading,
    Unloading,
}

#[derive(Debug)]
pub enum AudioAction {
    Gen(AudioGenAction),
    Narrator(NarratorAction),
    Words(WordAction),
    SavedBook(SavedBookAction),
    Picker(crate::audio_picker::PickerAction),
    Load {
        model: AudioModelEntry,
        device: Device,
    },
    Unload,
    Release,
    /// Give an installed model a name of the user's own (the id never changes).
    RenameModel {
        id: String,
        name: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioOperationReport {
    pub previous_models: Vec<String>,
    pub vram_after_mb: Option<u32>,
}

#[derive(Debug)]
pub enum AudioReply {
    Generation(AudioGenReply),
    Narrators(NarratorReply),
    Words(WordReply),
    SavedBook(SavedBookReply),
    Picker(crate::audio_picker::PickerReply),
    LeaseChecked(Option<Lease>),
    Loaded {
        model: String,
        device: Device,
        result: Result<(), String>,
        engine: String,
        presets: Vec<String>,
        lease: Option<Lease>,
        vram_before_mb: Option<u32>,
        vram_free_mb: Option<u32>,
        vram_after_mb: Option<u32>,
        previous_models: Vec<String>,
    },
    Unloaded {
        result: Result<AudioOperationReport, String>,
        lease: Option<Lease>,
    },
    Released {
        result: Result<AudioOperationReport, String>,
        lease: Option<Lease>,
        preserve_loaded_model: bool,
    },
}

#[derive(Debug)]
pub struct AudioState {
    pub enabled: bool,
    /// What the pickers call each installed model: the user's name, else the short name.
    pub model_labels: std::collections::BTreeMap<String, String>,
    /// The model being renamed and the text typed so far.
    pub renaming_model: Option<(String, String)>,
    pub book: AudioBookState,
    pub generation: AudioGenState,
    pub narrators: AudioNarratorState,
    pub words: AudioWordsState,
    pub saved_books: AudioSavedBooksState,
    pub picker: crate::audio_picker::AudioPickerState,
    pub models: Vec<AudioModelEntry>,
    pub selected_model: Option<String>,
    pub device: Device,
    pub confirm_unload: bool,
    pub confirm_modal: Option<ConfirmUnload>,
    pub loaded_model: Option<String>,
    /// The model the last Unload freed: Load is not outlined for it until a model is chosen.
    pub just_unloaded: Option<String>,
    pub busy: bool,
    /// Set while a load, unload or release of the speech model is running.
    pub model_op: Option<ModelOp>,
    /// Generation is added in 9.14; unload and release already guard it.
    pub generating: bool,
    pub error: Option<String>,
    pub lease: Option<Lease>,
    pub previous_models: Vec<String>,
    pub vram_before_mb: Option<u32>,
    pub vram_free_mb: Option<u32>,
    pub vram_after_mb: Option<u32>,
    /// Help > Quick start window is showing.
    pub help_open: bool,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            enabled: false,
            model_labels: Default::default(),
            renaming_model: None,
            book: AudioBookState::default(),
            generation: AudioGenState::default(),
            narrators: AudioNarratorState::default(),
            words: AudioWordsState::default(),
            saved_books: AudioSavedBooksState::default(),
            picker: crate::audio_picker::AudioPickerState::default(),
            models: Vec::new(),
            selected_model: None,
            device: Device::Gpu,
            confirm_unload: true,
            confirm_modal: None,
            loaded_model: None,
            just_unloaded: None,
            busy: false,
            model_op: None,
            generating: false,
            error: None,
            lease: None,
            previous_models: Vec::new(),
            vram_before_mb: None,
            vram_free_mb: None,
            vram_after_mb: None,
            help_open: false,
        }
    }
}

impl AudioState {
    /// The name to show for a model id.
    pub fn model_label(&self, id: &str) -> String {
        self.model_labels
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_owned())
    }

    pub fn tabs() -> Vec<AudioRibbonTab> {
        AudioRibbonTab::ALL.to_vec()
    }

    pub fn select_model(&mut self, id: &str) {
        let installed = self.models.iter().any(|model| model.id == id);
        self.just_unloaded = None;
        self.selected_model = Some(id.to_owned());
        self.error = None;
        if installed {
            self.sync_narrator_engine();
        }
    }

    /// Points the Narrators list at the chosen model's engine, so only its narrators show.
    pub fn sync_narrator_engine(&mut self) {
        let engine = self.selected_entry().map(|model| model.engine.clone());
        if engine != self.narrators.shown_engine {
            self.narrators.shown_engine = engine;
            self.narrators.search.clear();
            if self
                .narrators
                .selected
                .as_deref()
                .is_some_and(|name| !self.narrators.usable().iter().any(|n| n.name == name))
            {
                self.narrators.select(None);
            }
        }
    }

    pub fn load_blocked(&self) -> Option<&'static str> {
        if let Some(reason) = blocked_reason(self, GuardedOperation::LoadOrUnload) {
            Some(reason)
        } else if !self.enabled {
            Some("Audio is not available in this build.")
        } else if self.loaded_model.is_some() {
            Some("Unload the current Audio model first.")
        } else if self.device == Device::Gpu && self.lease.is_some() {
            Some("Release the model using the GPU first.")
        } else if self.selected_model.is_none() {
            Some("Choose an installed Audio model first.")
        } else {
            None
        }
    }

    pub fn unload_blocked(&self) -> Option<&'static str> {
        if let Some(reason) = blocked_reason(self, GuardedOperation::LoadOrUnload) {
            Some(reason)
        } else if self.loaded_model.is_none() {
            Some("No Audio model is loaded in this window.")
        } else {
            None
        }
    }

    /// The button to press next, outlined in the accent: Unload while a model is loaded,
    /// Load once the chosen one can load.
    pub fn next_step(&self) -> Option<crate::models::NextStep> {
        use crate::models::NextStep;
        let selected = self.selected_model.as_deref()?;
        match self.loaded_model.as_deref() {
            Some(_) => self.unload_blocked().is_none().then_some(NextStep::Unload),
            None if self.just_unloaded.as_deref() == Some(selected) => None,
            None => self.load_blocked().is_none().then_some(NextStep::Load),
        }
    }

    pub fn request_load(&mut self, chat_models: &ModelList) -> Option<Action> {
        if self.load_blocked().is_some() {
            return None;
        }
        let model = self.selected_entry()?.clone();
        if self.device == Device::Gpu
            && self.confirm_unload
            && let Some(chat_model) = chat_models
                .models
                .iter()
                .find(|model| matches!(model.status.as_deref(), Some("loaded" | "loading")))
        {
            self.confirm_modal = Some(ConfirmUnload {
                audio_model: model.id,
                chat_model: chat_model.id.clone(),
                dont_ask_again: false,
            });
            return None;
        }
        Some(self.start_load(model))
    }

    pub fn confirm_load(&mut self) -> Option<Action> {
        let modal = self.confirm_modal.take()?;
        if modal.dont_ask_again {
            self.confirm_unload = false;
        }
        let model = self
            .models
            .iter()
            .find(|model| model.id == modal.audio_model)?
            .clone();
        Some(self.start_load(model))
    }

    pub fn cancel_confirm(&mut self) {
        self.confirm_modal = None;
    }

    pub fn request_unload(&mut self) -> Option<Action> {
        if let Some(reason) = self.unload_blocked() {
            self.error = Some(reason.into());
            return None;
        }
        self.busy = true;
        self.model_op = Some(ModelOp::Unloading);
        self.error = None;
        Some(Action::Audio(AudioAction::Unload))
    }

    pub fn request_release(&mut self) -> Option<Action> {
        if let Some(reason) = blocked_reason(self, GuardedOperation::LoadOrUnload) {
            self.error = Some(reason.into());
            return None;
        }
        self.lease.as_ref()?;
        self.busy = true;
        self.model_op = Some(ModelOp::Unloading);
        self.error = None;
        Some(Action::Audio(AudioAction::Release))
    }

    pub fn chat_lease_reason(&self) -> Option<String> {
        self.lease.as_ref().map(|lease| {
            format!(
                "The GPU is in use by {} ({}).",
                lease.owner_name(),
                lease.model
            )
        })
    }

    fn selected_entry(&self) -> Option<&AudioModelEntry> {
        let id = self.selected_model.as_deref()?;
        self.models.iter().find(|model| model.id == id)
    }

    fn start_load(&mut self, model: AudioModelEntry) -> Action {
        self.busy = true;
        self.model_op = Some(ModelOp::Loading);
        self.error = None;
        Action::Audio(AudioAction::Load {
            model,
            device: self.device,
        })
    }
}

#[cfg(test)]
#[path = "audio_state_tests.rs"]
mod tests;
