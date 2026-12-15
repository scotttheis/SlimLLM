//! The Audio Help page shown from the Audio ribbon.

use eframe::egui::{self, Sense};

pub(crate) fn help_item_id(label: &str) -> egui::Id {
    egui::Id::unique(("audio-help-item", label))
}

pub(crate) fn show(ui: &mut egui::Ui) {
    let heading = ui.heading("Audio Help");
    ui.interact(heading.rect, help_item_id("Audio Help"), Sense::hover());
    ui.columns(2, |columns| {
        columns[0].vertical(|ui| {
            ui.label(crate::theme::strong("Quick start"));
            tutorial_step(
                ui,
                "Open a book",
                "Use Open Text / EPUB or Paste Text on the left, or Tools to open a saved book.",
            );
            tutorial_step(
                ui,
                "Add narrators",
                "Choose a loaded-engine preset, a WAV clip of at least 3 seconds, or a converted voice prompt.",
            );
            tutorial_step(
                ui,
                "Assign a narrator",
                "Click any part of a line's row other than a button or narrator dropdown to select it, then click a narrator in the right-hand list or use its narrator menu. Ctrl-click selects lines and Shift-click selects a range.",
            );
            tutorial_step(
                ui,
                "Generate",
                "Load a model on the right, then press Generate All or Generate Selected Line.",
            );
            tutorial_step(
                ui,
                "Export",
                "Pick MP3 or M4B at the bottom left and press Export Audiobook.",
            );
        });
        columns[1].vertical(|ui| {
            ui.label(crate::theme::strong("Keys and selection"));
            shortcut(ui, "Ctrl+S", "Save the current working book.");
            shortcut(ui, "Ctrl-click", "Select or deselect one line.");
            shortcut(ui, "Shift-click", "Select a range of lines.");
        });
    });
}

fn tutorial_step(ui: &mut egui::Ui, title: &str, detail: &str) {
    ui.horizontal_wrapped(|ui| {
        let response = ui.label(crate::theme::strong(title));
        ui.interact(response.rect, help_item_id(title), Sense::hover());
        ui.label(detail);
    });
}

fn shortcut(ui: &mut egui::Ui, key: &str, detail: &str) {
    let response = ui.label(crate::theme::strong(key));
    ui.interact(response.rect, help_item_id(key), Sense::hover());
    ui.label(detail);
}

#[cfg(test)]
#[path = "audio_help_tests.rs"]
mod tests;
