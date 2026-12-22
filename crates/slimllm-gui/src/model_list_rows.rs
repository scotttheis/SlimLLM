//! Shared section controls for the Chat and Audio model pickers.

use eframe::egui::{self, Button, FontSelection, RichText, TextStyle};

use crate::hub_state::HubAction;
use crate::state::Action;
use crate::theme;

pub(crate) const FOLDER_ROW: &str = "Look in another folder…";
pub(crate) const SUGGESTED_LABEL: &str = "SUGGESTED FOR YOUR GRAPHICS CARD";
pub(crate) const DOWNLOAD: &str = "↓";

/// The sign on a model that still has to be downloaded: large and heavy, in the accent color.
pub(crate) fn download_sign(ui: &egui::Ui) -> RichText {
    RichText::new(DOWNLOAD)
        .font(crate::theme_fonts::semibold(22.0))
        .color(theme::colors(ui).accent)
}

pub(crate) fn size_text(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb < 9.95 {
        format!("{gb:.1} GB")
    } else {
        format!("{gb:.0} GB")
    }
}

pub(crate) fn graphics_memory_line(ui: &mut egui::Ui, vram_mib: Option<u64>) {
    let line = match vram_mib {
        Some(mib) => format!(
            "Your graphics card: {} — suggested models fit it.",
            graphics_memory_size(mib)
        ),
        None => {
            "Couldn't read your graphics card's memory — showing the smallest models.".to_owned()
        }
    };
    ui.label(theme::muted(ui, line));
}

fn graphics_memory_size(mib: u64) -> String {
    let gb = format!("{:.1}", mib as f64 / 1024.0);
    format!("{} GB", gb.trim_end_matches('0').trim_end_matches('.'))
}

pub(crate) fn graphics_memory_badge(
    min_vram_mib: Option<u64>,
    gpu_vram_mib: Option<u64>,
) -> Option<String> {
    let (Some(required), Some(available)) = (min_vram_mib, gpu_vram_mib) else {
        return None;
    };
    if required <= available {
        Some("Fits your card".into())
    } else {
        Some(format!("Needs about {}", graphics_memory_size(required)))
    }
}

pub(crate) fn row_text(ui: &egui::Ui, name: RichText, note: Option<String>) -> egui::WidgetText {
    let Some(note) = note else {
        return name.into();
    };
    let mut job = egui::text::LayoutJob::default();
    for part in [name, theme::muted(ui, format!("\n{note}"))] {
        part.append_to(
            &mut job,
            ui.style(),
            FontSelection::Style(TextStyle::Button),
            egui::Align::Center,
        );
    }
    job.into()
}

pub(crate) fn section_label(ui: &mut egui::Ui, label: &str) {
    ui.separator();
    ui.label(theme::muted(ui, label));
}

pub(crate) fn more_is_open(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.data(|data| data.get_temp(id)).unwrap_or(false)
}

/// Draws the shared collapsed More section. Returns whether one of its rows was chosen.
pub(crate) fn more_section<T>(
    ui: &mut egui::Ui,
    rows: &[T],
    id: egui::Id,
    mut draw_row: impl FnMut(&mut egui::Ui, &T) -> bool,
) -> bool {
    if rows.is_empty() {
        return false;
    }

    ui.separator();
    let open = more_is_open(ui.ctx(), id);
    let title = if open {
        "More models ▼"
    } else {
        "More models ▶"
    };
    if ui.add(Button::selectable(false, title)).clicked() {
        ui.ctx().data_mut(|data| data.insert_temp(id, !open));
    }

    let mut chosen = false;
    if open {
        for row in rows {
            chosen |= draw_row(ui, row);
        }
    }
    if chosen {
        ui.close();
    }
    chosen
}

pub(crate) fn folder_row(ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.separator();
    let folder = RichText::new(FOLDER_ROW).color(theme::colors(ui).accent);
    if ui
        .add(Button::selectable(false, folder))
        .on_hover_text("Finds models in that folder too. They stay where they are.")
        .clicked()
    {
        actions.push(Action::Hub(HubAction::PickFolder));
        ui.close();
    }
}

pub(crate) fn more_id() -> egui::Id {
    egui::Id::unique("model-picker-more")
}
