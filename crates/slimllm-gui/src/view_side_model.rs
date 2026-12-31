//! The model card of the right panel: the model list, its state, and Load / Unload.

use eframe::egui::{self, Button, ComboBox, RichText};

use slimllm_core::favorites::FavoriteKind;

#[cfg(test)]
use super::test_popup_id_key;
use super::{get, hub};
use crate::hub_state::HubAction;
use crate::model_rows::{heart_id, model_row, remeasure_list_when_it_changes};
use crate::models::{NextStep, is_loaded, label};
use crate::state::{Action, GuiState};
use crate::theme;
use crate::view_widgets::next_step_button;

pub(super) fn model_picker(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let current = state
        .settings
        .model
        .clone()
        .unwrap_or_else(|| "(server's choice)".into());
    let mut chosen = None;
    let can_choose = state.streaming.is_none() && !state.model_list.op_running;
    let loaded_color = theme::colors(ui).ok;
    // The list may reach down to the bottom of the window, so every model shows without
    // scrolling (it still scrolls if the window is too short to fit them all).
    let below = ui.ctx().content_rect().bottom()
        - ui.cursor().top()
        - ui.spacing().interact_size.y
        - 2.0 * theme::SP6;
    let kind = FavoriteKind::Chat;
    let mut hearted = None;
    let ready = hub::ready_models(state);
    let combo = ComboBox::from_id_salt("model-picker")
        .width(ui.available_width())
        .height(below.max(ui.spacing().combo_height))
        .truncate()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .selected_text(current.as_str())
        .show_ui(ui, |ui| {
            let ready_row = |ui: &mut egui::Ui,
                             model: &slimllm_core::engine::ModelEntry,
                             chosen: &mut Option<String>,
                             hearted: &mut Option<String>| {
                let selected = state.settings.model.as_deref() == Some(model.id.as_str());
                let mut text = RichText::new(label(model));
                if state.model_list.error.is_none() && is_loaded(model) {
                    text = text.color(loaded_color);
                }
                let size = model
                    .size_bytes
                    .map(hub::size_text)
                    .unwrap_or_else(|| "Size unknown".into());
                let note = hub::found_note(state, &model.id)
                    .map_or(size.clone(), |origin| format!("{size} · {origin}"));
                let text = hub::row_text(ui, text, Some(note));
                let favorite = state.favorites.is_favorite(kind, &model.id);
                let id = heart_id(kind, &model.id);
                let click = model_row(ui, can_choose, selected, text, favorite, id);
                if click.chosen {
                    *chosen = Some(model.id.clone());
                    ui.close();
                }
                if click.heart {
                    *hearted = Some(model.id.clone());
                }
            };
            // Favorites come before everything, the suggestions included.
            let (favorites, rest): (Vec<_>, Vec<_>) = ready
                .iter()
                .cloned()
                .partition(|m| state.favorites.is_favorite(kind, &m.id));
            if !favorites.is_empty() {
                ui.label(theme::muted(ui, "FAVORITES"));
                for model in state.favorites_first(kind, &favorites, |m| &m.id) {
                    ready_row(ui, model, &mut chosen, &mut hearted);
                }
                ui.separator();
            }
            if let Some(id) = hub::pick_rows(ui, state, can_choose, &mut hearted) {
                chosen = Some(id);
            }
            let picked = hub::pick_ids(state);
            let others: Vec<_> = rest
                .into_iter()
                .filter(|m| !picked.contains(&m.id))
                .collect();
            if ready.is_empty() {
                ui.label(theme::muted(ui, "No models listed."));
            } else if state.hub.available && !others.is_empty() {
                if picked.is_empty() {
                    ui.label(theme::muted(ui, "READY"));
                } else {
                    hub::section_label(ui, "ALSO ON THIS PC");
                }
            }
            for model in &others {
                ready_row(ui, model, &mut chosen, &mut hearted);
            }
            if state.hub.available
                && let Some(id) = hub::download_rows(ui, state, can_choose, actions)
            {
                chosen = Some(id);
            }
        });
    // `ComboBox` names its list by adding "popup" to the button's id.
    let popup = combo.response.id.with("popup");
    // The Favorites heading changes the list's height, so their number is part of its key.
    let favorites = ready
        .iter()
        .filter(|m| state.favorites.is_favorite(kind, &m.id))
        .count() as u64;
    let rows = hub::rows_key(ui.ctx(), state, &ready).wrapping_add(favorites << 32);
    remeasure_list_when_it_changes(ui.ctx(), popup, rows);
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(test_popup_id_key(), (popup, combo.response.rect)));
    // Opening the list re-reads it, so statuses are current.
    if combo.response.clicked() {
        state.reload_favorites();
        actions.push(Action::FetchModels);
        if state.hub.available {
            actions.push(Action::Hub(HubAction::Fetch));
        }
    }
    if let Some(id) = hearted {
        state.toggle_favorite(kind, &id);
    }
    if let Some(id) = chosen {
        state.choose_model(&id);
    }
}

/// The router's state for the chosen model, as a dot and a word (top right of the card).
pub(super) fn model_state(ui: &mut egui::Ui, state: &GuiState) {
    let colors = theme::colors(ui);
    let missing = state
        .settings
        .model
        .as_deref()
        .and_then(|id| state.not_downloaded(id))
        .map(|entry| format!("Not downloaded · {}", hub::size_text(entry.bytes_total())));
    let (word, color) = match state.model_status.as_deref() {
        None if missing.is_some() => (missing.as_deref().unwrap_or_default(), colors.muted),
        Some("loaded") => ("Loaded", colors.ok),
        Some("loading") => ("Loading...", colors.warn),
        Some("sleeping") => ("Sleeping", colors.muted),
        Some("unloaded") => ("Not loaded", colors.danger),
        Some(_) => ("Unknown", colors.muted),
        None if state.model_list.models.is_empty() => ("No models yet", colors.muted),
        None => ("Choose a model", colors.muted),
    };
    let getting = get::status_word(ui, state);
    let (word, color, loading) = match &getting {
        Some((word, color, busy)) => (word.as_str(), *color, *busy),
        None => (
            word,
            color,
            state.model_status.as_deref() == Some("loading"),
        ),
    };
    // Right-to-left: the word comes first, then the dot, then a spinner at the far left.
    let mut text = RichText::new(word).color(color);
    if loading {
        text = text.strong();
    }
    ui.label(text);
    let (dot, _) = ui.allocate_exact_size(egui::vec2(theme::SP2, theme::SP2), egui::Sense::hover());
    ui.painter().circle_filled(dot.center(), theme::SP1, color);
    if state.model_list.fetch_shown() || state.model_list.op_running || loading {
        ui.add(egui::Spinner::new().color(theme::colors(ui).accent));
    }
}

/// What the folder change is doing or did, under the status row.
pub(super) fn models_folder_note(ui: &mut egui::Ui, state: &GuiState) {
    let busy = state.model_list.folder_busy;
    if busy {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(theme::colors(ui).accent));
            ui.label(theme::muted(ui, "Restarting the engine..."));
        });
    } else if let Some(note) = state.model_list.folder_note.clone() {
        ui.label(theme::muted(ui, note));
    }
}

pub(super) fn load_buttons(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let count = if state.can_change_models_folder {
        4.0
    } else {
        3.0
    };
    let width = ((ui.available_width() - (count - 1.0) * theme::SP2) / count).floor();
    let size = egui::vec2(width, 26.0);
    ui.horizontal(|ui| {
        // Four words must fit the narrowest pane, or they push it out of the window.
        ui.spacing_mut().button_padding.x = theme::SP1;
        let next = state.next_step();
        let blocked = state.load_blocked_reason();
        let load = next_step_button(
            ui,
            blocked.is_none(),
            next == Some(NextStep::Load),
            "Load",
            size,
            egui::Id::unique("chat-load"),
        )
        .on_hover_text("Load the model into memory")
        .on_disabled_hover_text(blocked.unwrap_or_default());
        if load.clicked() {
            actions.extend(state.request_load());
        }
        // Unload's place is Stop while the chosen model downloads.
        let stop = state.stoppable_get().is_some();
        let blocked = state.unload_blocked().filter(|_| !stop);
        let target = state.unload_target();
        let hover = match &target {
            _ if stop => "Stop the download; Load continues it later".to_owned(),
            Some(id) if state.settings.model.as_ref() != Some(id) => {
                format!("Unload {id}, the model in memory now")
            }
            _ => "Free the model's memory".to_owned(),
        };
        let unload = next_step_button(
            ui,
            blocked.is_none(),
            next == Some(NextStep::Unload),
            if stop { "Stop" } else { "Unload" },
            size,
            egui::Id::unique("chat-unload"),
        )
        .on_hover_text(hover)
        .on_disabled_hover_text(blocked.unwrap_or_default());
        if unload.clicked() {
            actions.extend(if stop {
                state.request_stop_get()
            } else {
                state.request_unload()
            });
        }
        if ui
            .add_enabled(
                !state.engine_busy() && !state.model_list.op_running,
                Button::new("Refresh").min_size(size),
            )
            .on_hover_text(
                "Rescan the models folder and drop models that are gone (restarts the engine)",
            )
            .clicked()
        {
            actions.push(Action::RefreshModels);
        }
        if state.can_change_models_folder {
            let button = ui
                .add_enabled(!state.engine_busy(), Button::new("Folder...").min_size(size))
                .on_hover_text(
                    "Models folder: choose the folder to take models from. Subfolders are searched too.                      The engine restarts.",
                );
            if button.clicked() {
                actions.extend(state.request_models_folder());
            }
        }
    });
}
