//! Voice's models in the app (MODELS_DESIGN.md §1, §8.3): turning Voice on first gets the
//! models it cannot run without, one after the other, then starts it as before.

use slimllm_core::models::{Availability, Entry, Kind};

use crate::hub_state::HubAction;
use crate::state::{Action, GuiState};

impl GuiState {
    /// The Voice models in the hub's order.
    pub(crate) fn voice_entries(&self) -> impl Iterator<Item = &Entry> {
        self.hub.by_kind(Kind::Voice)
    }

    /// The models Voice cannot run without that are not on this PC yet.
    pub(crate) fn voice_needed_missing(&self) -> Vec<&Entry> {
        if !self.hub.available {
            return Vec::new();
        }
        self.voice_entries()
            .filter(|entry| entry.suggested && entry.availability != Availability::Ready)
            .collect()
    }

    /// The switch was flipped. Off stops a running download too; on with a needed model
    /// missing starts the downloads (the start itself follows in `voice_get_step`).
    pub fn voice_switch(&mut self, on: bool) -> Option<Action> {
        if !on {
            let cancel = self
                .voice_downloading()
                .map(|id| Action::Hub(HubAction::Cancel(id)));
            self.voice_give_up();
            self.voice.set_on(false);
            return cancel;
        }
        if self.voice.getting || self.voice.is_on() {
            return None;
        }
        if self.voice_needed_missing().is_empty() {
            self.voice.set_on(true);
            return None;
        }
        self.voice.getting = true;
        self.voice.asked = None;
        self.hub.last_error = None;
        self.voice_get_step()
    }

    /// The Get button of a Voice row. A model that needs sign-in opens the connect dialog.
    pub fn voice_get(&mut self, id: &str) -> Option<Action> {
        let entry = self.voice_entries().find(|e| e.id == id)?;
        if entry.availability == Availability::Ready || self.hub.downloading.contains_key(id) {
            return None;
        }
        if entry.availability == Availability::NeedsSignIn {
            self.hf_dialog = true;
            self.hub.hf.attention = !self.hub.hf.connected;
            return None;
        }
        self.hub.last_error = None;
        Some(Action::Hub(HubAction::Get(id.to_owned())))
    }

    /// The Stop button of a downloading Voice row; a pending start is given up.
    pub fn voice_stop_get(&mut self, id: &str) -> Option<Action> {
        self.voice_give_up();
        self.hub
            .downloading
            .contains_key(id)
            .then(|| Action::Hub(HubAction::Cancel(id.to_owned())))
    }

    fn voice_give_up(&mut self) {
        self.voice.getting = false;
        self.voice.asked = None;
    }

    /// The needed model being downloaded now, if any.
    fn voice_downloading(&self) -> Option<String> {
        self.voice_entries()
            .find(|e| self.hub.downloading.contains_key(&e.id))
            .map(|e| e.id.clone())
    }

    /// Called every frame: while Voice waits for its models, asks for the next one; when
    /// all are here, refreshes the setup and starts. A failed download ends the wait (the
    /// hub's error is shown; the switch goes back off).
    pub fn voice_get_step(&mut self) -> Option<Action> {
        if !self.voice.getting || self.voice_downloading().is_some() {
            return None;
        }
        if self.hub.last_error.is_some() {
            self.voice_give_up();
            return None;
        }
        let Some(next) = self
            .voice_needed_missing()
            .first()
            .map(|e| (e.id.clone(), e.availability.clone()))
        else {
            self.voice_give_up();
            self.voice.refresh_setup = true;
            self.voice.set_on(true);
            return None;
        };
        let (id, availability) = next;
        if availability == Availability::NeedsSignIn {
            self.voice_give_up();
            self.hf_dialog = true;
            self.hub.hf.attention = !self.hub.hf.connected;
            return None;
        }
        if self.voice.asked.as_deref() == Some(id.as_str()) {
            return None;
        }
        self.voice.asked = Some(id.clone());
        Some(Action::Hub(HubAction::Get(id)))
    }

    /// "Downloading 43 %" for the model Voice is getting now.
    pub(crate) fn voice_progress_word(&self) -> Option<String> {
        let id = self.voice_downloading()?;
        let &(done, total) = self.hub.downloading.get(&id)?;
        if total == 0 {
            return Some("Preparing...".into());
        }
        let percent = u128::from(done.min(total)) * 100 / u128::from(total);
        Some(format!("Downloading {percent} %"))
    }
}

#[cfg(test)]
#[path = "voice_models_tests.rs"]
mod tests;
