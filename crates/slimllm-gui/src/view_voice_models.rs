//! The "Voice models" list under Voice's switch: each model with its state and a Get or
//! Stop button, open while a needed model is missing.

use eframe::egui::{self, Button, RichText};
use slimllm_core::models::{Availability, Entry};

use crate::model_list_rows::{graphics_memory_badge, graphics_memory_line, row_text, size_text};
use crate::state::{Action, GuiState};
use crate::theme;

pub(crate) const HEADER: &str = "Voice models";

/// What a row says under the model's name.
pub(crate) fn state_note(state: &GuiState, entry: &Entry) -> String {
    let size = if entry.bytes_total() > 0 {
        size_text(entry.bytes_total())
    } else {
        "Size unknown".into()
    };
    let status = if let Some(&(done, total)) = state.hub.downloading.get(&entry.id) {
        if total == 0 {
            "Preparing...".into()
        } else {
            let percent = u128::from(done.min(total)) * 100 / u128::from(total);
            format!("Downloading {percent} %")
        }
    } else {
        match &entry.availability {
            Availability::Ready => "Ready".into(),
            Availability::NeedsSignIn => "needs a Hugging Face sign-in".into(),
            Availability::NeedsTerms { .. } => "Accept its terms on Hugging Face first".into(),
            Availability::Unavailable(why) => why.clone(),
            _ => "not on this PC yet".into(),
        }
    };
    let mut notes = vec![size];
    if let Some(badge) = graphics_memory_badge(entry.min_vram_mib, state.hub.gpu_vram_mib) {
        notes.push(badge);
    }
    notes.push(status);
    notes.join(" · ")
}

pub fn voice_models(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.hub.available || state.voice_entries().next().is_none() {
        return;
    }
    let missing = !state.voice_needed_missing().is_empty();
    egui::CollapsingHeader::new(HEADER)
        .id_salt("voice-models")
        .default_open(missing)
        .show(ui, |ui| {
            graphics_memory_line(ui, state.hub.gpu_vram_mib);
            let rows: Vec<Entry> = state.voice_entries().cloned().collect();
            for entry in &rows {
                row(ui, state, entry, actions);
            }
        });
}

fn row(ui: &mut egui::Ui, state: &mut GuiState, entry: &Entry, actions: &mut Vec<Action>) {
    let downloading = state.hub.downloading.contains_key(&entry.id);
    let note = state_note(state, entry);
    ui.horizontal_wrapped(|ui| {
        let text = row_text(ui, RichText::new(&entry.name), Some(note));
        ui.add(egui::Label::new(text).wrap())
            .on_hover_text(&entry.about);
        if entry.availability == Availability::Ready {
            return;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (label, tip) = if downloading {
                ("Stop", "Stop downloading; Get picks it up again")
            } else {
                ("Get", "Download this model")
            };
            if ui.add(Button::new(label)).on_hover_text(tip).clicked() {
                let action = if downloading {
                    state.voice_stop_get(&entry.id)
                } else {
                    state.voice_get(&entry.id)
                };
                actions.extend(action);
            }
        });
    });
    if downloading && let Some(&(done, total)) = state.hub.downloading.get(&entry.id) {
        let fraction = if total == 0 {
            0.0
        } else {
            done as f32 / total as f32
        };
        ui.add(egui::ProgressBar::new(fraction.clamp(0.0, 1.0)).desired_height(theme::SP1));
    }
}
