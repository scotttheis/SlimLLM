//! Audio's right bar: installed models, device, lease controls and errors, then narrators. (VRAM use is in
//! the window's status bar: vram_watch.rs.)

use eframe::egui::{self, AtomExt as _, Button, RichText, Shape, Stroke, vec2};

use slimllm_audio::traits::Device;
use slimllm_core::favorites::FavoriteKind;
use slimllm_core::models::{Availability, Entry, Kind};

use crate::audio_state::{AudioState, ModelOp};
use crate::model_rows::{heart_id, model_row};
use crate::state::{Action, GuiState};
use crate::theme;

pub(super) use crate::model_list_rows::{
    SUGGESTED_LABEL, download_sign, folder_row, graphics_memory_badge, graphics_memory_line,
    more_is_open, more_section, row_text, section_label, size_text,
};

#[path = "audio_side_gpu.rs"]
pub(crate) mod gpu;
#[path = "audio_side_rename.rs"]
mod rename;
use rename::model_rename;

#[path = "audio_side_controls.rs"]
mod controls;
use controls::load_buttons;
#[cfg(test)]
pub(crate) use controls::{load_id, unload_id};

pub(crate) fn model_id(id: &str) -> egui::Id {
    egui::Id::unique(("audio-model", id))
}

pub fn side_panel(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        if crate::view_widgets::theme_row(ui) {
            state.pane_reset.push(slimllm_core::panes::PaneTab::Audio);
        }
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .id_salt("audio-side-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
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

/// Laid out like Chat's "Model and settings": a title, the state of the model top right
/// (dot, word, spinner while it loads), then one card with the dropdown, device and
/// Load / Unload. Downloads sit in their own card below.
fn settings(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    // Picks up a model chosen anywhere (dropdown, picker download, MCP) before drawing.
    state.audio.sync_narrator_engine();
    ui.label(theme::title("Model"));
    ui.add_space(theme::SP2);
    ui.horizontal(|ui| {
        ui.label(theme::section(ui, "SPEECH MODEL"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            crate::audio_picker_view::model_state(ui, state);
        });
    });
    crate::audio_picker_view::download_status(ui, state);
    card(ui, |ui| {
        if state.audio.models.is_empty()
            && state.audio.loaded_model.is_none()
            && !state.hub.available
        {
            ui.label(theme::muted(
                ui,
                "No speech model yet. Download one below; the default is quick and clear.",
            ));
        } else {
            model_picker(ui, state, actions);
        }
        ui.add_space(theme::SP1);
        device_row(ui, state);
        gpu::gpu_libraries(ui, state, actions);
        ui.add_space(theme::SP1);
        load_buttons(ui, state, actions);
        crate::idle_unload::keep_loaded_row(ui, state, crate::idle_unload::Tab::Audio);
        if let Some(note) = loaded_note(state) {
            ui.label(theme::muted(ui, note));
        }
        if let Some(error) = &state.audio.error {
            ui.label(
                RichText::new(error)
                    .size(theme::TEXT_SMALL)
                    .color(theme::colors(ui).danger),
            );
        }
    });
    ui.add_space(theme::SP3);
    ui.label(theme::section(
        ui,
        if state.hub.available {
            "YOUR OWN MODELS"
        } else {
            "GET MODELS"
        },
    ));
    card(ui, |ui| {
        crate::audio_picker_view::picker(ui, state, actions)
    });
    // Only when the loaded model has narrators it can speak; otherwise nothing to pick.
    if crate::audio_narr_view::has_narrator_options(state) {
        ui.add_space(theme::SP3);
        ui.label(theme::section(ui, "NARRATORS"));
        card(ui, |ui| {
            crate::audio_narr_view::narrators_section(ui, state)
        });
    }
    ui.add_space(theme::SP2);
}

/// One group of settings on a raised card, full panel width.
fn card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    theme::card_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        contents(ui);
    });
}

/// The speech model's state as a word and the reason for its color.
pub(crate) fn state_word(audio: &AudioState) -> (&'static str, StateTone) {
    match (audio.busy, audio.model_op) {
        (true, Some(ModelOp::Loading)) => ("Loading...", StateTone::Working),
        (true, Some(ModelOp::Unloading)) => ("Unloading...", StateTone::Working),
        _ if audio.loaded_model.is_some() => ("Loaded", StateTone::Ok),
        _ if audio.models.is_empty() => ("No models yet", StateTone::Quiet),
        _ => ("Not loaded", StateTone::Off),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StateTone {
    Ok,
    Working,
    Off,
    Quiet,
}

/// Audio's installed models and the hub's missing models.
fn model_picker(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui);
    let current = state
        .audio
        .selected_model
        .clone()
        .or_else(|| state.audio.loaded_model.clone())
        .map(|id| state.audio.model_label(&id))
        .unwrap_or_else(|| "Choose a speech model".into());
    let loaded = state.audio.loaded_model.clone();
    let mut selected_text = RichText::new(current.as_str());
    if loaded.is_some() && loaded == state.audio.selected_model {
        selected_text = selected_text.color(colors.ok);
    }
    let can_choose = !state.audio.busy;
    let mut chosen = None;
    let kind = FavoriteKind::Audio;
    let more_id = egui::Id::unique("audio-model-picker-more");
    let mut hearted = None;
    let combo = egui::ComboBox::from_id_salt("audio-model-picker")
        .width(ui.available_width())
        .truncate()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .selected_text(selected_text)
        .show_ui(ui, |ui| {
            if state.hub.available {
                graphics_memory_line(ui, state.hub.gpu_vram_mib);
            }
            if !state.audio.models.is_empty() {
                section_label(ui, "READY");
            }
            for model in state.favorites_first(kind, &state.audio.models, |m| &m.id) {
                let selected = state.audio.selected_model.as_deref() == Some(model.id.as_str());
                let size = state
                    .audio
                    .picker
                    .catalog
                    .iter()
                    .find(|entry| entry.id == model.id)
                    .map(|entry| entry.size_bytes)
                    .filter(|bytes| *bytes > 0)
                    .map(size_text)
                    .unwrap_or_else(|| "Size unknown".into());
                let note = format!(
                    "{size} · up to about {} while generating",
                    crate::audio_picker_view::vram_text(model.approx_vram_mb)
                );
                let mut text = RichText::new(state.audio.model_label(&model.id));
                if loaded.as_deref() == Some(model.id.as_str()) {
                    text = text.color(colors.ok);
                }
                let text = row_text(ui, text, Some(note));
                let favorite = state.favorites.is_favorite(kind, &model.id);
                let id = heart_id(kind, &model.id);
                let click = model_row(ui, can_choose, selected, text, favorite, id);
                ui.interact(click.rect, model_id(&model.id), egui::Sense::hover());
                if click.chosen {
                    chosen = Some(model.id.clone());
                    ui.close();
                }
                if click.heart {
                    hearted = Some(model.id.clone());
                }
            }

            if state.hub.available {
                let (suggested, more): (Vec<_>, Vec<_>) = state
                    .hub
                    .by_kind(Kind::Audio)
                    .filter(|entry| entry.availability != Availability::Ready)
                    .filter(|entry| !state.audio.models.iter().any(|model| model.id == entry.id))
                    .partition(|entry| entry.suggested);
                if !suggested.is_empty() {
                    section_label(ui, SUGGESTED_LABEL);
                    for entry in suggested {
                        if hub_model_row(ui, state, entry) {
                            chosen = Some(entry.id.clone());
                        }
                    }
                }
                more_section(ui, &more, more_id, |ui, entry| {
                    if hub_model_row(ui, state, entry) {
                        chosen = Some(entry.id.clone());
                        true
                    } else {
                        false
                    }
                });
                folder_row(ui, actions);
            }
        });
    ui.interact(combo.response.rect, picker_id(), egui::Sense::hover());
    let popup = combo.response.id.with("popup");
    let hub_rows = state
        .hub
        .by_kind(Kind::Audio)
        .filter(|entry| entry.availability != Availability::Ready)
        .filter(|entry| !state.audio.models.iter().any(|model| model.id == entry.id))
        .count();
    crate::model_rows::remeasure_list_when_it_changes(
        ui.ctx(),
        popup,
        (state.audio.models.len() + hub_rows) as u64 + u64::from(more_is_open(ui.ctx(), more_id)),
    );
    if combo.response.clicked() {
        state.reload_favorites();
    }
    if let Some(id) = hearted {
        state.toggle_favorite(kind, &id);
    }
    if let Some(id) = chosen {
        state.audio.select_model(&id);
    }
    model_rename(ui, state, actions);
}

fn hub_model_row(ui: &mut egui::Ui, state: &GuiState, entry: &Entry) -> bool {
    let mut notes = vec![size_text(entry.bytes_total())];
    if let Some(badge) = graphics_memory_badge(entry.min_vram_mib, state.hub.gpu_vram_mib) {
        notes.push(badge);
    }
    notes.push("not on this PC yet".into());
    let note = notes.join(" · ");
    let text = row_text(ui, RichText::new(&entry.name), Some(note));
    let selected = state.audio.selected_model.as_deref() == Some(entry.id.as_str());
    let sign = download_sign(ui);
    let row = Button::selectable(
        selected,
        (
            text.atom_grow(true).atom_align(egui::Align2::LEFT_CENTER),
            sign,
        ),
    )
    .min_size(egui::vec2(ui.available_width(), 0.0));
    let response = ui
        .add_enabled(!state.audio.busy, row)
        .on_hover_text(&entry.about);
    ui.interact(response.rect, model_id(&entry.id), egui::Sense::hover());
    if response.clicked() {
        ui.close();
    }
    response.clicked()
}

pub(crate) fn picker_id() -> egui::Id {
    egui::Id::unique("audio-model-picker-box")
}

/// GPU or CPU, on one row inside the card.
fn device_row(ui: &mut egui::Ui, state: &mut GuiState) {
    ui.horizontal(|ui| {
        ui.label(theme::muted(ui, "Run on"));
        ui.add_enabled_ui(
            !state.audio.busy && state.audio.loaded_model.is_none(),
            |ui| {
                let device = state.audio.device;
                let clicked = crate::view_widgets::segmented(
                    ui,
                    &[
                        ("GPU", device == Device::Gpu),
                        ("CPU", device == Device::Cpu),
                    ],
                );
                if clicked[0].clicked() {
                    state.audio.device = Device::Gpu;
                }
                if clicked[1].clicked() {
                    state.audio.device = Device::Cpu;
                }
            },
        );
    });
}

/// Names the loaded model only when the dropdown shows a different one.
fn loaded_note(state: &GuiState) -> Option<String> {
    let loaded = state.audio.loaded_model.as_deref()?;
    let selected = state.audio.selected_model.as_deref()?;
    (selected != loaded).then(|| format!("Loaded: {loaded}"))
}

#[cfg(test)]
#[path = "audio_side_tests.rs"]
mod tests;
