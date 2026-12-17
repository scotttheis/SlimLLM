//! The Images model picker, including registered local folders.

use eframe::egui::{self, RichText};
use slimllm_core::models::{Availability, Kind};
use slimllm_image::ops_types::State as ImageStatusState;

use super::{installing, model_id, picker_id};
use crate::audio_side::{graphics_memory_badge, graphics_memory_line, row_text, size_text};
use crate::image_state::{ImageAction, ImageModel};
use crate::state::{Action, GuiState};
use crate::theme;

/// The id of the built-in picture model.
static PICTURE_MODEL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    slimllm_image::Catalog::built_in()
        .map(|catalog| catalog.id)
        .unwrap_or_default()
});

/// The picture models: the hub's list when it has Images entries, else the built-in catalog.
/// Installed ones first.
pub(crate) fn rows(state: &GuiState) -> Vec<ImageModel> {
    // The list also holds the Improve model, which is not one to pick here.
    let mut rows: Vec<ImageModel> = state
        .hub
        .by_kind(Kind::Image)
        .filter(|entry| entry.id == *PICTURE_MODEL)
        .map(|entry| ImageModel {
            id: entry.id.clone(),
            name: entry.name.clone(),
            bytes: entry.bytes_total(),
            installed: entry.availability == Availability::Ready,
            local: false,
        })
        .collect();
    for model in &state.image.models {
        if !rows.iter().any(|row| row.id == model.id) {
            rows.push(model.clone());
        }
    }
    rows.sort_by_key(|row| !row.installed);
    rows
}

/// The chosen model's id: the saved choice when it is in the list, otherwise the first row.
pub(super) fn chosen(state: &GuiState, rows: &[ImageModel]) -> Option<String> {
    let saved = state.image.chosen_model.as_deref();
    rows.iter()
        .find(|row| Some(row.id.as_str()) == saved)
        .or_else(|| rows.first())
        .map(|row| row.id.clone())
}

pub(super) fn picker(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let rows = rows(state);
    if rows.is_empty() {
        ui.label(theme::muted(ui, "No picture model is known to this build."));
        return;
    }
    let current = chosen(state, &rows);
    let name = rows
        .iter()
        .find(|row| Some(&row.id) == current.as_ref())
        .map_or_else(String::new, |row| row.name.clone());
    let can_choose = state.image.status.state == ImageStatusState::Idle
        && !state.image.switching_model
        && !state.image.elsewhere
        && !installing(state);
    let mut picked = None;
    ui.add_enabled_ui(can_choose, |ui| {
        let combo = egui::ComboBox::from_id_salt("image-model-picker")
            .width(ui.available_width())
            .truncate()
            .selected_text(name)
            .show_ui(ui, |ui| {
                if state.hub.available {
                    graphics_memory_line(ui, state.hub.gpu_vram_mib);
                }
                for row in &rows {
                    let status = if row.installed {
                        "on this PC".to_owned()
                    } else if row.local {
                        "model files missing".to_owned()
                    } else {
                        "not on this PC yet".to_owned()
                    };
                    let size = if row.bytes > 0 {
                        format!("{} download", size_text(row.bytes))
                    } else {
                        "Size unknown".to_owned()
                    };
                    let min_vram_mib = state
                        .hub
                        .by_kind(Kind::Image)
                        .find(|entry| entry.id == row.id)
                        .and_then(|entry| entry.min_vram_mib);
                    let mut notes = vec![size];
                    if let Some(badge) = graphics_memory_badge(min_vram_mib, state.hub.gpu_vram_mib)
                    {
                        notes.push(badge);
                    } else if let Some(minimum) = min_vram_mib {
                        notes.push(format!("Minimum about {} GB VRAM", minimum.div_ceil(1024)));
                    }
                    notes.push(status);
                    let text = row_text(ui, RichText::new(&row.name), Some(notes.join(" · ")));
                    let selected = current.as_deref() == Some(row.id.as_str());
                    // No favorites for pictures yet, so no heart.
                    let width = ui.available_width();
                    let click = ui.add(
                        egui::Button::selectable(selected, text).min_size(egui::vec2(width, 0.0)),
                    );
                    ui.interact(click.rect, model_id(&row.id), egui::Sense::hover());
                    if click.clicked() && (!row.local || row.installed) {
                        picked = Some(row.id.clone());
                        ui.close();
                    }
                }
            });
        ui.interact(combo.response.rect, picker_id(), egui::Sense::hover())
            .on_disabled_hover_text("Wait until the picture or the install is done.");
    });
    if let Some(id) = picked.filter(|id| Some(id) != current.as_ref()) {
        actions.push(Action::Image(ImageAction::SelectModel(id)));
    } else if state.image.chosen_model.is_none() {
        state.image.chosen_model = current;
    }
}
