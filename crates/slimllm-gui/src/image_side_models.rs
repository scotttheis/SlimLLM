//! The Images model picker, including registered local folders.

use eframe::egui::{self, AtomExt as _, RichText};
use slimllm_core::favorites::FavoriteKind;
use slimllm_core::models::{Availability, Kind};
use slimllm_image::ops_types::State as ImageStatusState;

use super::{installing, model_id, picker_id};
use crate::image_state::{ImageAction, ImageModel};
use crate::model_list_rows::{
    download_sign, graphics_memory_badge, graphics_memory_line, row_text, section_label, size_text,
};
use crate::model_rows::{heart_id, model_row};
use crate::state::{Action, GuiState};
use crate::theme;

/// The heading above a shipped model and what it is best at, by its place in the list.
const GROUPS: [(&str, &str); 2] = [
    ("BEST FOR YOUR COMPUTER", "Everyday pictures and edits"),
    ("BEST UNCENSORED", "Uncensored pictures and edits"),
];

/// Which heading a shipped model belongs under: the regular one for this card's memory, or
/// the uncensored one. `None` for a folder the user added.
fn group(id: &str, vram_mib: Option<u64>) -> Option<usize> {
    let regular = slimllm_image::Catalog::regular(vram_mib).ok()?;
    let uncensored = slimllm_image::Catalog::uncensored(vram_mib).ok()?;
    if id == regular.id {
        Some(0)
    } else {
        (id == uncensored.id).then_some(1)
    }
}

/// The picture models: the hub's list when it has Images entries, else the built-in catalog.
/// Installed ones first.
pub(crate) fn rows(state: &GuiState) -> Vec<ImageModel> {
    // The list also holds the Improve model, which is not one to pick here.
    let mut rows: Vec<ImageModel> = state
        .hub
        .by_kind(Kind::Image)
        .filter(|entry| {
            group(&entry.id, state.hub.gpu_vram_mib).is_some()
                || entry.availability == Availability::Ready
                    && slimllm_image::Catalog::by_id(&entry.id).is_some()
        })
        .map(|entry| ImageModel {
            id: entry.id.clone(),
            name: entry.name.clone(),
            bytes: entry.bytes_total(),
            installed: entry.availability == Availability::Ready,
            local: false,
        })
        .collect();
    for model in &state.image.models {
        // Shipped models meant for other memory sizes are listed only when already here.
        if !model.installed
            && group(&model.id, state.hub.gpu_vram_mib).is_none()
            && slimllm_image::Catalog::by_id(&model.id).is_some()
        {
            continue;
        }
        if !rows.iter().any(|row| row.id == model.id) {
            rows.push(model.clone());
        }
    }
    // Regular, then uncensored, then the folders the user added.
    rows.sort_by_key(|row| {
        (
            group(&row.id, state.hub.gpu_vram_mib).unwrap_or(GROUPS.len()),
            !row.installed,
        )
    });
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
    let mut hearted = None;
    let kind = FavoriteKind::Image;
    let mut opened = false;
    ui.add_enabled_ui(can_choose, |ui| {
        let combo = egui::ComboBox::from_id_salt("image-model-picker")
            .width(ui.available_width())
            .truncate()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .selected_text(name)
            .show_ui(ui, |ui| {
                // One row. `place` tells the heart of a favorite from the same model's
                // heart further down.
                let mut draw = |ui: &mut egui::Ui, row: &ImageModel, place: &str| {
                    let status = if row.installed {
                        "on this PC"
                    } else if row.local {
                        "model files missing"
                    } else {
                        "not on this PC yet"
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
                    notes.push(status.to_owned());
                    let mut note = notes.join(" · ");
                    if let Some(at) = group(&row.id, state.hub.gpu_vram_mib) {
                        note = format!("{note}\n{}", GROUPS[at].1);
                    }
                    let text = row_text(ui, RichText::new(&row.name), Some(note));
                    let selected = current.as_deref() == Some(row.id.as_str());
                    let (rect, chosen) = if row.installed {
                        let favorite = state.favorites.is_favorite(kind, &row.id);
                        let heart = heart_id(kind, &format!("{place}{}", row.id));
                        let click = model_row(ui, true, selected, text, favorite, heart);
                        if click.heart {
                            hearted = Some(row.id.clone());
                        }
                        (click.rect, click.chosen)
                    } else {
                        let sign = download_sign(ui);
                        let button = egui::Button::selectable(
                            selected,
                            (
                                text.atom_grow(true).atom_align(egui::Align2::LEFT_CENTER),
                                sign,
                            ),
                        )
                        .min_size(egui::vec2(ui.available_width(), 0.0));
                        let click = ui.add(button);
                        (click.rect, click.clicked())
                    };
                    if place.is_empty() {
                        ui.interact(rect, model_id(&row.id), egui::Sense::hover());
                    }
                    if chosen && (!row.local || row.installed) {
                        picked = Some(row.id.clone());
                        ui.close();
                    }
                };
                if state.hub.available {
                    graphics_memory_line(ui, state.hub.gpu_vram_mib);
                }
                let favorites: Vec<_> = state
                    .favorites_first(kind, &rows, |row| &row.id)
                    .into_iter()
                    .filter(|row| row.installed && state.favorites.is_favorite(kind, &row.id))
                    .collect();
                if !favorites.is_empty() {
                    ui.label(theme::muted(ui, "FAVORITES"));
                    for row in favorites {
                        draw(ui, row, "favorite:");
                    }
                }
                for row in &rows {
                    match group(&row.id, state.hub.gpu_vram_mib) {
                        Some(at) => section_label(ui, GROUPS[at].0),
                        None => {
                            ui.separator();
                        }
                    }
                    draw(ui, row, "");
                }
            });
        opened = combo.response.clicked();
        ui.interact(combo.response.rect, picker_id(), egui::Sense::hover())
            .on_disabled_hover_text("Wait until the picture or the install is done.");
    });
    if opened {
        state.reload_favorites();
    }
    if let Some(id) = hearted {
        state.toggle_favorite(kind, &id);
    }
    if let Some(id) = picked.filter(|id| Some(id) != current.as_ref()) {
        actions.push(Action::Image(ImageAction::SelectModel(id)));
    } else if state.image.chosen_model.is_none() {
        state.image.chosen_model = current;
    }
}
