//! Shared section controls for the Chat and Audio model pickers.

use eframe::egui::{self, Button, FontSelection, RichText, TextStyle};

use crate::hub_state::HubAction;
use crate::state::Action;
use crate::theme;

pub(crate) const FOLDER_ROW: &str = "Look in another folder…";
pub(crate) const SUGGESTED_LABEL: &str = "SUGGESTED FOR YOUR GRAPHICS CARD";
pub(crate) const DOWNLOAD: &str = "↓";

pub(crate) fn size_text(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb < 9.95 {
        format!("{gb:.1} GB")
    } else {
        format!("{gb:.0} GB")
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
