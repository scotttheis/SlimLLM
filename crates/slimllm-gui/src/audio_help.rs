//! The Audio Help page shown from the Audio ribbon.

use eframe::egui::{self, Sense};
use slimllm_core::app_info::{AUDIO_KEYS, AUDIO_STEPS};

pub(crate) fn help_item_id(label: &str) -> egui::Id {
    egui::Id::unique(("audio-help-item", label))
}

pub(crate) fn show(ui: &mut egui::Ui) {
    let heading = ui.heading("Audio Help");
    ui.interact(heading.rect, help_item_id("Audio Help"), Sense::hover());
    ui.columns(2, |columns| {
        columns[0].vertical(|ui| {
            ui.label(crate::theme::strong("Quick start"));
            for (title, detail) in AUDIO_STEPS {
                tutorial_step(ui, title, detail);
            }
        });
        columns[1].vertical(|ui| {
            ui.label(crate::theme::strong("Keys and selection"));
            for (key, detail) in AUDIO_KEYS {
                shortcut(ui, key, detail);
            }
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
