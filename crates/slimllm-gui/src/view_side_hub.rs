//! The Chat model list with the model hub (MODELS_DESIGN.md §1): Ready models first, then the
//! ones suggested for this graphics card, then the rest, and "Look in another folder...".
//! Without a hub (the engine is not the app's own) the list is only what the engine offers.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use eframe::egui::{self, AtomExt as _, Button, RichText};
use slimllm_core::engine::ModelEntry;
use slimllm_core::models::{Availability, Entry, Kind};

#[cfg(test)]
pub(super) use crate::model_list_rows::FOLDER_ROW;
pub(super) use crate::model_list_rows::{
    SUGGESTED_LABEL, folder_row, graphics_memory_badge, graphics_memory_line, more_id,
    more_is_open, more_section, row_text, section_label, size_text,
};
use crate::model_rows::{heart_id, model_row};
use crate::state::{Action, GuiState};
use slimllm_core::favorites::FavoriteKind;

impl GuiState {
    /// The hub entry of a Chat model that still has to be downloaded. `None` when it can be
    /// used: a model the engine lists is usable whatever the hub says (a file of the same
    /// name but another size, for example).
    pub(crate) fn not_downloaded(&self, engine_id: &str) -> Option<&Entry> {
        if !self.hub.available || self.model_list.models.iter().any(|m| m.id == engine_id) {
            return None;
        }
        self.hub
            .chat_entry(engine_id)
            .filter(|entry| entry.availability != Availability::Ready)
    }

    /// First run, engine ready, no Chat model here yet: choose the suggested starter, so the
    /// next click is Load (which downloads it). Never changes a choice already made.
    pub(crate) fn preselect_starter(&mut self) {
        if self.settings.model.is_some() || self.setup.engine_missing() || !self.hub.available {
            return;
        }
        if !ready_models(self).is_empty() {
            return;
        }
        let starter = self
            .hub
            .by_kind(Kind::Chat)
            .find(|e| e.suggested && e.availability != Availability::Ready)
            .and_then(|e| e.engine_id.clone());
        if let Some(id) = starter {
            self.settings.model = Some(id);
        }
    }
}

/// The usable models: what the engine lists, then what the hub found that the engine has not
/// read yet (or all of them while the engine is off).
pub(super) fn ready_models(state: &GuiState) -> Vec<ModelEntry> {
    let mut models = state.model_list.models.clone();
    if state.hub.available {
        for model in &mut models {
            if model.size_bytes.is_none()
                && let Some(entry) = state.hub.chat_entry(&model.id)
            {
                let bytes = entry.bytes_total();
                model.size_bytes = (bytes > 0).then_some(bytes);
            }
        }
        for entry in state.hub.by_kind(Kind::Chat) {
            if let Some(id) = &entry.engine_id
                && entry.availability == Availability::Ready
                && !models.iter().any(|m| &m.id == id)
            {
                let bytes = entry.bytes_total();
                models.push(ModelEntry {
                    id: id.clone(),
                    status: None,
                    size_bytes: (bytes > 0).then_some(bytes),
                });
            }
        }
    }
    models
}

/// "from LM Studio" for a model used from another program's folder.
pub(super) fn found_note(state: &GuiState, engine_id: &str) -> Option<String> {
    if !state.hub.available {
        return None;
    }
    let place = state.hub.chat_entry(engine_id)?.place.as_ref()?;
    match place.found_in.as_deref()? {
        own if own.starts_with("SlimLLM") => None,
        "Added folder" => Some("from a folder you added".into()),
        program => Some(format!("from {program}")),
    }
}

/// The headings of the two groups of picks.
pub(crate) const BEST_LABEL: &str = "BEST FOR YOUR COMPUTER";
pub(crate) const UNCENSORED_LABEL: &str = "BEST UNCENSORED";

/// The named picks for this computer's memory: (engine id, what it is best at, entry).
/// Coding and stories first, then the uncensored pair. Empty for a hub without them.
fn picks(state: &GuiState) -> Vec<(&str, &'static str, &Entry)> {
    let Some(pick) = slimllm_core::setup::parts().pick(state.hub.gpu_vram_mib) else {
        return Vec::new();
    };
    let roles = [
        "Coding · sees pictures",
        "Creative",
        "Uncensored coding · sees pictures",
        "Uncensored creative",
    ];
    pick.ids()
        .into_iter()
        .zip(roles)
        .filter_map(|(id, role)| {
            let entry = state.hub.by_kind(Kind::Chat).find(|e| e.id == id)?;
            Some((entry.engine_id.as_deref()?, role, entry))
        })
        .collect()
}

/// The engine ids of the picks, so the lists below do not repeat them.
pub(super) fn pick_ids(state: &GuiState) -> Vec<String> {
    picks(state).iter().map(|p| p.0.to_owned()).collect()
}

/// The top of the list: the best models for this computer, then the best uncensored ones.
/// Returns the engine id of a clicked model.
pub(super) fn pick_rows(
    ui: &mut egui::Ui,
    state: &GuiState,
    enabled: bool,
    hearted: &mut Option<String>,
) -> Option<String> {
    if !state.hub.available {
        return None;
    }
    let picks = picks(state);
    if picks.is_empty() {
        return None;
    }
    graphics_memory_line(ui, state.hub.gpu_vram_mib);
    let mut chosen = None;
    let mut group = "";
    for (id, role, entry) in picks {
        let label = if role.starts_with("Uncensored") {
            UNCENSORED_LABEL
        } else {
            BEST_LABEL
        };
        if label != group {
            section_label(ui, label);
            group = label;
        }
        let ready = state.not_downloaded(id).is_none();
        let size = size_text(entry.bytes_total());
        let status = if ready {
            "on this PC"
        } else {
            "not on this PC yet"
        };
        let note = format!("{size} · {status}\n{role}");
        let text = row_text(ui, RichText::new(&entry.name), Some(note));
        let selected = state.settings.model.as_deref() == Some(id);
        // A model on this PC can be made a favorite; one that is not shows the download sign.
        let clicked = if ready {
            let kind = FavoriteKind::Chat;
            let favorite = state.favorites.is_favorite(kind, id);
            // The same model can also be under Favorites, so this heart has its own id.
            let heart = heart_id(kind, &format!("pick:{id}"));
            let click = model_row(ui, enabled, selected, text, favorite, heart);
            if click.heart {
                *hearted = Some(id.to_owned());
            }
            click.chosen
        } else {
            let sign = crate::model_list_rows::download_sign(ui);
            let row = Button::selectable(
                selected,
                (
                    text.atom_grow(true).atom_align(egui::Align2::LEFT_CENTER),
                    sign,
                ),
            )
            .min_size(egui::vec2(ui.available_width(), 0.0));
            ui.add_enabled(enabled, row)
                .on_hover_text(&entry.about)
                .clicked()
        };
        if clicked {
            chosen = Some(id.to_owned());
            ui.close();
        }
    }
    chosen
}

/// The models to download, the "More models" switch and the folder row, below the Ready
/// models. Returns the engine id of a clicked model.
pub(super) fn download_rows(
    ui: &mut egui::Ui,
    state: &GuiState,
    enabled: bool,
    actions: &mut Vec<Action>,
) -> Option<String> {
    let picked = pick_ids(state);
    if state.hub.available && picked.is_empty() {
        graphics_memory_line(ui, state.hub.gpu_vram_mib);
    }
    let (suggested, more): (Vec<_>, Vec<_>) = state
        .hub
        .by_kind(Kind::Chat)
        // A model already shown as a pick (under either of its entries) is not repeated.
        .filter(|entry| {
            !picks(state)
                .iter()
                .any(|(_, _, pick)| pick.name == entry.name)
        })
        .filter_map(|entry| {
            let id = entry.engine_id.as_deref()?;
            (state.not_downloaded(id).is_some() && !picked.iter().any(|p| p == id))
                .then_some((id, entry))
        })
        .partition(|(_, entry)| entry.suggested);
    let mut chosen = None;
    if !suggested.is_empty() {
        section_label(ui, SUGGESTED_LABEL);
        for (id, entry) in suggested {
            if download_row(ui, state, enabled, id, entry) {
                chosen = Some(id.to_owned());
            }
        }
    }
    more_section(ui, &more, more_id(), |ui, (id, entry)| {
        if download_row(ui, state, enabled, id, entry) {
            chosen = Some((*id).to_owned());
            true
        } else {
            false
        }
    });
    folder_row(ui, actions);
    if chosen.is_some() {
        ui.close();
    }
    chosen
}

/// One model that is not on this PC: name, size and a download sign. True when clicked.
fn download_row(
    ui: &mut egui::Ui,
    state: &GuiState,
    enabled: bool,
    engine_id: &str,
    entry: &Entry,
) -> bool {
    let mut notes = vec![size_text(entry.bytes_total())];
    if let Some(badge) = graphics_memory_badge(entry.min_vram_mib, state.hub.gpu_vram_mib) {
        notes.push(badge);
    }
    notes.push("not on this PC yet".into());
    let note = notes.join(" · ");
    let text = row_text(ui, RichText::new(&entry.name), Some(note));
    let sign = crate::model_list_rows::download_sign(ui);
    let selected = state.settings.model.as_deref() == Some(engine_id);
    let row = Button::selectable(
        selected,
        (
            text.atom_grow(true).atom_align(egui::Align2::LEFT_CENTER),
            sign,
        ),
    )
    .min_size(egui::vec2(ui.available_width(), 0.0));
    ui.add_enabled(enabled, row)
        .on_hover_text(&entry.about)
        .clicked()
}

/// Changes whenever the list's rows do (see `remeasure_list_when_it_changes`).
pub(super) fn rows_key(ctx: &egui::Context, state: &GuiState, ready: &[ModelEntry]) -> u64 {
    if !state.hub.available {
        return ready.len() as u64;
    }
    let mut hasher = DefaultHasher::new();
    (ready.len(), more_is_open(ctx, more_id())).hash(&mut hasher);
    for entry in state.hub.by_kind(Kind::Chat) {
        let ready = entry.availability == Availability::Ready;
        (&entry.id, entry.suggested, ready, entry.place.is_some()).hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
#[path = "view_side_hub_tests.rs"]
mod tests;
