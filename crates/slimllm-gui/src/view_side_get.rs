//! Load on a model that is not here yet: download it first, show how far it is, then load.

use eframe::egui::{self, RichText};
use slimllm_core::models::{Availability, Entry};

use crate::hub_state::HubAction;
use crate::state::{Action, GuiState};
use crate::theme;

/// What the chosen model's download is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GetPhase {
    Downloading {
        done: u64,
        total: u64,
    },
    /// Asked for with no progress yet, or done and the engine still has to read it.
    Preparing,
    Stopped,
}

impl GuiState {
    /// The hub entry of the chosen Chat model, if the hub knows it.
    fn chosen_entry(&self) -> Option<&Entry> {
        self.hub.chat_entry(self.settings.model.as_deref()?)
    }

    /// The chosen model is not on this computer, so Load downloads it.
    pub(crate) fn chosen_missing(&self) -> Option<&Entry> {
        self.not_downloaded(self.settings.model.as_deref()?)
    }

    pub(crate) fn get_phase(&self) -> Option<GetPhase> {
        let id = &self.chosen_entry()?.id;
        if self.model_list.get_stopped.as_ref() == Some(id) {
            let here = self.chosen_missing().is_none() && !self.hub.downloading.contains_key(id);
            return (!here).then_some(GetPhase::Stopped);
        }
        if let Some(&(done, total)) = self.hub.downloading.get(id) {
            return Some(GetPhase::Downloading { done, total });
        }
        (self.hub.load_when_done.as_ref() == Some(id)
            && self.model_status.is_none()
            && !self.setup.chat_engine_needs_setup())
        .then_some(GetPhase::Preparing)
    }

    /// Why Load cannot start a download now; `Some(None)` when it can, `None` when Load has
    /// nothing to download.
    pub(crate) fn get_blocked(&self) -> Option<Option<&'static str>> {
        let running = self
            .chosen_entry()
            .is_some_and(|e| self.hub.downloading.contains_key(&e.id));
        match self.get_phase() {
            Some(GetPhase::Stopped) if running => Some(Some("The download is stopping.")),
            Some(GetPhase::Downloading { .. }) => Some(Some("The model is downloading.")),
            Some(GetPhase::Preparing) => Some(Some("The model is getting ready.")),
            _ => self.chosen_missing().map(|_| None),
        }
    }

    /// Load on a missing model: download it, or ask for the sign-in it needs.
    pub(crate) fn request_get(&mut self) -> Option<Action> {
        let entry = self.chosen_missing()?;
        let id = entry.id.clone();
        let sign_in = matches!(entry.availability, Availability::NeedsSignIn);
        self.model_list.keep_selection = true;
        self.model_list.just_unloaded = None;
        if sign_in {
            self.hf_dialog = true;
            self.hub.hf.attention = !self.hub.hf.connected;
            return None;
        }
        self.model_list.op_error = None;
        self.model_list.get_stopped = None;
        self.hub.last_error = None;
        self.hub.load_when_done = Some(id.clone());
        Some(Action::Hub(HubAction::Get(id)))
    }

    /// The id Stop would cancel: the chosen model's running download.
    pub(crate) fn stoppable_get(&self) -> Option<String> {
        match self.get_phase() {
            Some(GetPhase::Downloading { .. }) => self.chosen_entry().map(|e| e.id.clone()),
            _ => None,
        }
    }

    /// The Stop button (Unload's place while the chosen model downloads).
    pub(crate) fn request_stop_get(&mut self) -> Option<Action> {
        let id = self.stoppable_get()?;
        self.hub.load_when_done = None;
        self.model_list.get_stopped = Some(id.clone());
        Some(Action::Hub(HubAction::Cancel(id)))
    }

    /// Once the engine lists a model that Load downloaded: the normal load request, once.
    /// Waits while the engine or Audio is busy; a model no longer chosen is left alone.
    pub(crate) fn load_after_get(&mut self) -> Option<Action> {
        let id = self.hub.load_when_done.as_ref()?;
        if self.hub.downloading.contains_key(id) {
            return None;
        }
        let entry = self.hub.entries.iter().find(|e| &e.id == id)?;
        let engine_id = entry.engine_id.clone()?;
        if !self.model_list.models.iter().any(|m| m.id == engine_id) {
            return None;
        }
        let stopped = self.model_list.get_stopped.as_ref() == Some(id);
        if stopped || self.settings.model.as_ref() != Some(&engine_id) {
            self.hub.load_when_done = None;
            return None;
        }
        self.model_status = self.listed_status();
        if matches!(self.model_status.as_deref(), Some("loaded" | "loading")) {
            self.hub.load_when_done = None;
            return None;
        }
        if self.engine_busy() || self.streaming.is_some() || self.load_blocked_reason().is_some() {
            return None;
        }
        self.hub.load_when_done = None;
        self.request_load()
    }
}

/// The status word while the model downloads: text, colour, and whether a spinner turns.
pub(super) fn status_word(
    ui: &egui::Ui,
    state: &GuiState,
) -> Option<(String, egui::Color32, bool)> {
    let colors = theme::colors(ui);
    Some(match state.get_phase()? {
        GetPhase::Downloading { done, total } => {
            let word = match percent(done, total) {
                Some(percent) => format!("Downloading {percent} %"),
                None => "Downloading...".to_owned(),
            };
            (word, colors.warn, true)
        }
        GetPhase::Preparing => ("Getting ready...".to_owned(), colors.warn, true),
        GetPhase::Stopped => ("Stopped · Load to continue".to_owned(), colors.muted, false),
    })
}

/// "1.2 of 2.8 GB", right-aligned under the status word.
pub(super) fn size_line(ui: &mut egui::Ui, state: &GuiState) {
    if let Some(GetPhase::Downloading { done, total }) = state.get_phase()
        && total > 0
    {
        ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
            ui.label(theme::muted(ui, size_of(done, total)));
        });
    }
}

/// The thin bar under the card.
pub(super) fn progress_bar(ui: &mut egui::Ui, state: &GuiState) {
    let Some(GetPhase::Downloading { done, total }) = state.get_phase() else {
        return;
    };
    let size = egui::vec2(ui.available_width(), 3.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let colors = theme::colors(ui);
    ui.painter()
        .rect_filled(rect, 1.5, colors.muted.gamma_multiply(0.3));
    let part = done.min(total) as f32 / total.max(1) as f32;
    let filled = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * part, 3.0));
    ui.painter().rect_filled(filled, 1.5, colors.accent);
}

/// The page of the chosen model when its terms must be accepted first: the hub says so, or
/// the download that just failed did (its error names the page).
fn terms_page(state: &GuiState) -> Option<String> {
    let entry = state.chosen_missing()?;
    if let Availability::NeedsTerms { page } = &entry.availability {
        return Some(page.clone());
    }
    let page = entry.page.as_ref().filter(|page| !page.is_empty())?;
    let error = state.hub.last_error.as_ref()?;
    error.contains(page.as_str()).then(|| page.clone())
}

/// Why the download did not happen, in plain words.
pub(super) fn notes(ui: &mut egui::Ui, state: &GuiState, actions: &mut Vec<Action>) {
    let danger = theme::colors(ui).danger;
    let red = |text: &str| RichText::new(text).size(theme::TEXT_SMALL).color(danger);
    let terms = terms_page(state);
    if let Some(error) = &state.hub.last_error
        && !terms.as_ref().is_some_and(|page| error.contains(page))
    {
        ui.label(red(error));
    }
    if let Some(page) = terms {
        ui.label(red("This model asks you to accept its terms first."));
        ui.horizontal(|ui| {
            if ui.link("Open its page").clicked() {
                actions.push(Action::Hub(HubAction::OpenUrl(page)));
            }
            ui.label(red("then press Load again."));
        });
    } else if state.hub.hf.attention && state.chosen_missing().is_some() {
        ui.label(red("This model needs you to sign in to Hugging Face."));
    }
}

fn percent(done: u64, total: u64) -> Option<u64> {
    (total > 0).then(|| (u128::from(done.min(total)) * 100 / u128::from(total)) as u64)
}

fn size_of(done: u64, total: u64) -> String {
    if total >= 1_000_000_000 {
        format!("{:.1} of {:.1} GB", done as f64 / 1e9, total as f64 / 1e9)
    } else {
        format!("{:.0} of {:.0} MB", done as f64 / 1e6, total as f64 / 1e6)
    }
}

#[cfg(test)]
#[path = "view_side_get_tests.rs"]
mod tests;
