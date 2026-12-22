//! The right panel "Model and settings": model picker with its state and Load / Unload,
//! then Tools and the chat's personality (in the Assistant tab: its character).

use eframe::egui::{self, Button, ComboBox, RichText};

use slimllm_core::favorites::FavoriteKind;

use crate::hub_state::HubAction;
use crate::model_rows::{heart_id, model_row, remeasure_list_when_it_changes};
use crate::models::{NextStep, is_loaded, label};
use crate::state::{Action, GuiState, Tool};
use crate::theme;
use crate::view_widgets::next_step_button;

#[path = "view_side_get.rs"]
mod get;
#[path = "view_side_hub.rs"]
mod hub;
#[path = "view_side_pickers.rs"]
mod pickers;
use pickers::{mode_buttons, prompt_picker};

pub fn side_panel(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    actions.extend(state.load_after_get());
    // The user section is laid out first at the bottom; the rest fills the space above it and
    // scrolls when the window is short, so the two never overlap.
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        user_section(ui, state);
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            // A solid bar (not egui's hover-only floating one) shows that settings
            // continue below when the window or an open ribbon leaves too little height.
            ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .id_salt("side-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Room on the right so the scroll bar never sits on the cards.
                    egui::Frame::new()
                        .inner_margin(egui::Margin {
                            right: theme::SP3 as i8,
                            ..Default::default()
                        })
                        .show(ui, |ui| settings(ui, state, actions));
                });
        });
    });
}

fn settings(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.label(theme::title("Model and settings"));
    ui.add_space(theme::SP2);
    ui.horizontal(|ui| {
        ui.label(theme::section(ui, "MODEL"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            model_state(ui, state);
        });
    });
    get::size_line(ui, state);
    card(ui, |ui| {
        model_picker(ui, state, actions);
        models_folder_note(ui, state);
        get::notes(ui, state, actions);
        load_buttons(ui, state, actions);
        mode_buttons(ui, state, actions);
        crate::idle_unload::keep_loaded_row(ui, state, crate::idle_unload::Tab::Chat);
        if let Some(loaded) = state.unload_target()
            && state.settings.model.as_ref() != Some(&loaded)
        {
            // The status above is the chosen model's; say which model is in memory.
            ui.label(theme::muted(ui, format!("Loaded: {loaded}")));
        }
        if let Some(error) = state.visible_model_error().map(str::to_owned) {
            let color = theme::colors(ui).danger;
            ui.label(RichText::new(error).size(theme::TEXT_SMALL).color(color));
        }
    });
    get::progress_bar(ui, state);
    ui.add_space(theme::SP3);
    let assistant = state.tool == Tool::Assistant;
    // Tools sit high so Internet and CLI stay visible without scrolling in a short window.
    ui.label(theme::section(ui, "TOOLS"));
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            crate::view_tools::internet_button(ui, state);
            if !assistant {
                cli_button(ui, state, actions);
            }
            crate::view_switches::md_button(ui, state, actions);
        });
        match state.cli_note.as_ref().filter(|_| !assistant) {
            Some(Ok(note)) => {
                ui.label(theme::muted(ui, note.clone()));
            }
            Some(Err(error)) => {
                let color = theme::colors(ui).danger;
                ui.label(RichText::new(error).size(theme::TEXT_SMALL).color(color));
            }
            None => {}
        }
        #[cfg(feature = "voice")]
        crate::view_voice::voice_section(ui, state, actions);
    });
    ui.add_space(theme::SP3);
    ui.label(theme::section(ui, "PERSONALITY"));
    card(ui, |ui| {
        if assistant {
            crate::avatar_pick::picker(ui, state, actions);
            return;
        }
        prompt_picker(ui, state);
        ui.add_space(theme::SP1);
        crate::view_presets::presets_dropdown(ui, state, actions);
    });
    ui.add_space(theme::SP2);
}

pub(crate) fn cli_button_id() -> egui::Id {
    egui::Id::unique("slimllm-cli-button")
}

/// Opens the chosen model in a terminal window with full access to this computer.
fn cli_button(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.can_open_cli {
        return;
    }
    let button = ui.add(Button::new("CLI")).on_hover_text(
        "Open this model in a terminal with FULL ACCESS: it can read, change and delete \
         files and run any command without asking.",
    );
    ui.interact(button.rect, cli_button_id(), egui::Sense::hover());
    if button.clicked() {
        state.cli_note = None;
        let agents = state
            .switches
            .md
            .then(|| state.switches.tools.agents_file.clone())
            .flatten();
        actions.push(Action::OpenCli(state.settings.model.clone(), agents));
    }
}

/// One group of settings on a raised card, full panel width.
fn card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    theme::card_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        contents(ui);
    });
}

/// Your name: shown above your messages in the chat and used in exports.
fn user_section(ui: &mut egui::Ui, state: &mut GuiState) {
    // Bottom-up layout: the first widget added sits lowest. Settings go here.
    if crate::view_widgets::theme_row(ui) {
        state.pane_reset.push(match state.tool {
            Tool::Assistant => slimllm_core::panes::PaneTab::Assistant,
            _ => slimllm_core::panes::PaneTab::Chat,
        });
    }
    let before = state.export.user_name.clone();
    ui.add(
        egui::TextEdit::singleline(&mut state.export.user_name)
            .hint_text(crate::export::DEFAULT_USER_NAME)
            .desired_width(f32::INFINITY),
    );
    ui.label(theme::section(ui, "YOU"));
    ui.separator();
    if before != state.export.user_name {
        state.save_export_prefs();
    }
}

fn model_picker(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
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

/// Where tests find the model list's id and the button's place.
#[cfg(test)]
pub(crate) fn test_popup_id_key() -> egui::Id {
    egui::Id::unique("test-model-picker-popup")
}

/// The router's state for the chosen model, as a dot and a word (top right of the card).
fn model_state(ui: &mut egui::Ui, state: &GuiState) {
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
fn models_folder_note(ui: &mut egui::Ui, state: &GuiState) {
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

fn load_buttons(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let count = if state.can_change_models_folder {
        4.0
    } else {
        3.0
    };
    let width = ((ui.available_width() - (count - 1.0) * theme::SP2) / count).floor();
    let size = egui::vec2(width, 26.0);
    ui.horizontal(|ui| {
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
