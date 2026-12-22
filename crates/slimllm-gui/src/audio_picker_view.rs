//! Draws the model picker under the installed models in Audio's right bar (task 9.18):
//! downloadable models with their size and what they are good for, progress with Cancel, the
//! sign-in step for gated models, "Add my own model..." and "Forget token".

use eframe::egui::{self, Align, Button, Layout, RichText, Sense, TextEdit};
use slimllm_audio::install::{Availability, CatalogEntry};

use crate::audio_picker::PickerAction;
use crate::audio_state::AudioAction;
use crate::state::{Action, GuiState};
use crate::theme;

pub(crate) fn download_id(id: &str) -> egui::Id {
    egui::Id::unique(("audio-picker-download", id))
}

pub(crate) fn add_own_id() -> egui::Id {
    egui::Id::unique("audio-picker-add-own")
}

/// The rows for models that are not installed yet, then the picker's own controls.
pub fn picker(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if state.hub.available {
        add_own_model(ui, state, actions);
        return;
    }
    let installed: Vec<String> = state.audio.models.iter().map(|m| m.id.clone()).collect();
    let rows: Vec<CatalogEntry> = state
        .audio
        .picker
        .catalog
        .iter()
        .filter(|e| !installed.contains(&e.id))
        .filter(|e| !matches!(e.availability, Availability::Unavailable(_)) || e.own)
        .cloned()
        .collect();
    // The right bar puts these under its own "GET MODELS" heading.
    for entry in &rows {
        row(ui, state, actions, entry);
    }
    sign_in(ui, state, actions);
    add_own_model(ui, state, actions);
    if let Some(message) = state.audio.picker.message.clone() {
        ui.label(theme::muted(ui, message));
    }
}

fn add_own_model(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.add_space(theme::SP1);
    ui.horizontal_wrapped(|ui| {
        let busy = state.audio.picker.downloading();
        let add = ui
            .add_enabled(!busy, Button::new("Add my own model..."))
            .on_hover_text("Use a folder with your own speech model (.safetensors)");
        ui.interact(add.rect, add_own_id(), Sense::hover());
        if add.clicked() {
            actions.push(Action::Audio(AudioAction::Picker(PickerAction::AddOwn)));
        }
        if state.audio.picker.has_token
            && ui
                .button("Forget token")
                .on_hover_text("Delete the saved Hugging Face token")
                .clicked()
        {
            actions.push(Action::Audio(AudioAction::Picker(
                PickerAction::ForgetToken,
            )));
        }
    });
}

/// The state word beside Audio's section title, including a hub download in progress.
pub(crate) fn model_state(ui: &mut egui::Ui, state: &GuiState) {
    let colors = theme::colors(ui);
    let progress = state
        .audio
        .selected_model
        .as_ref()
        .and_then(|id| state.hub.downloading.get(id));
    let (word, tone) = if let Some(&(done, total)) = progress {
        let word = if total == 0 {
            "Preparing...".to_owned()
        } else {
            let percent = (u128::from(done.min(total)) * 100 / u128::from(total)) as u64;
            format!("Downloading {percent} %")
        };
        (word, crate::audio_side::StateTone::Working)
    } else {
        let (word, tone) = crate::audio_side::state_word(&state.audio);
        (word.to_owned(), tone)
    };
    let working = tone == crate::audio_side::StateTone::Working;
    let color = match tone {
        crate::audio_side::StateTone::Ok => colors.ok,
        crate::audio_side::StateTone::Working => colors.warn,
        crate::audio_side::StateTone::Off => colors.danger,
        crate::audio_side::StateTone::Quiet => colors.muted,
    };
    let mut text = RichText::new(word).color(color);
    if working {
        text = text.strong();
    }
    ui.label(text);
    let (dot, _) = ui.allocate_exact_size(egui::vec2(theme::SP2, theme::SP2), Sense::hover());
    let alpha = if working {
        let t = ui.input(|input| input.time) as f32;
        ui.ctx().request_repaint();
        0.45 + 0.55 * (0.5 + 0.5 * (t * 4.0).sin())
    } else {
        1.0
    };
    ui.painter()
        .circle_filled(dot.center(), theme::SP1, color.gamma_multiply(alpha));
    if working || state.audio.picker.downloading() {
        ui.add(egui::Spinner::new().color(colors.accent));
    }
}

/// The size and thin progress bar shown below the Audio title while a hub Get runs.
pub(crate) fn download_status(ui: &mut egui::Ui, state: &GuiState) {
    let Some((done, total)) = state
        .audio
        .selected_model
        .as_ref()
        .and_then(|id| state.hub.downloading.get(id))
        .copied()
    else {
        return;
    };
    if total == 0 {
        return;
    }
    let size = if total >= 1_000_000_000 {
        format!("{:.1} of {:.1} GB", done as f64 / 1e9, total as f64 / 1e9)
    } else {
        format!("{:.0} of {:.0} MB", done as f64 / 1e6, total as f64 / 1e6)
    };
    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
        ui.label(theme::muted(ui, size));
    });
    let size = egui::vec2(ui.available_width(), 3.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let colors = theme::colors(ui);
    ui.painter()
        .rect_filled(rect, 1.5, colors.muted.gamma_multiply(0.3));
    let part = done.min(total) as f32 / total as f32;
    let filled = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * part, 3.0));
    ui.painter().rect_filled(filled, 1.5, colors.accent);
}

/// "Licence: ..." for a model that has one of its own; the user's own folders carry none.
pub(crate) fn licence_line(entry: &CatalogEntry) -> Option<String> {
    let licence = entry.licence.trim();
    (!entry.own && !licence.is_empty()).then(|| format!("Licence: {licence}"))
}

fn row(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>, entry: &CatalogEntry) {
    let colors = theme::colors(ui);
    ui.add_space(theme::SP1);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 110.0).max(80.0));
            let mut name = theme::strong(&entry.name);
            if entry.default {
                name = theme::strong(format!("{} (default)", entry.name));
            }
            ui.label(name);
            let size = if entry.size_bytes > 0 {
                format!("{} · ", size_text(entry.size_bytes))
            } else {
                String::new()
            };
            ui.label(theme::muted(ui, format!("{size}{}", entry.description)));
            if let Some(line) = licence_line(entry) {
                ui.label(theme::muted(ui, line));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let downloading_this = state
                .audio
                .picker
                .download
                .as_ref()
                .filter(|(id, _)| *id == entry.id)
                .map(|(_, progress)| progress.clone());
            if let Some(progress) = downloading_this {
                if ui.button("Cancel").clicked()
                    && let Some(action) = state.request_cancel_download()
                {
                    actions.push(action);
                }
                let percent = if progress.bytes_total > 0 {
                    progress.bytes_done as f32 / progress.bytes_total as f32
                } else {
                    0.0
                };
                ui.label(RichText::new(format!("{:.0}%", percent * 100.0)).color(colors.accent));
                ui.add(egui::Spinner::new().color(theme::colors(ui).accent));
                return;
            }
            let (label, hint) = match &entry.availability {
                Availability::Download => ("Download", "Download it into your Audio models folder"),
                Availability::NeedsConvert => {
                    ("Finish", "Convert its files so Audio can load them")
                }
                Availability::NeedsSignIn => ("Sign in...", "This model is gated on Hugging Face"),
                Availability::Installed => return,
                Availability::Unavailable(reason) => {
                    ui.label(theme::muted(ui, reason.clone()));
                    return;
                }
            };
            let busy = state.audio.picker.downloading();
            let button = if entry.availability == Availability::Download {
                theme::primary_button(ui, label)
            } else {
                Button::new(label)
            };
            let response = ui.add_enabled(!busy, button).on_hover_text(hint);
            ui.interact(response.rect, download_id(&entry.id), Sense::hover());
            if response.clicked()
                && let Some(action) = state.request_model_download(&entry.id)
            {
                actions.push(action);
            }
        });
    });
}

/// The sign-in step for a gated model: open its page to accept the terms, paste a token.
fn sign_in(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let Some(id) = state.audio.picker.sign_in_for.clone() else {
        return;
    };
    let url = slimllm_audio::manifest::Manifest::built_in()
        .ok()
        .and_then(|m| m.model(&id).map(|s| s.source.clone()))
        .unwrap_or_default();
    ui.add_space(theme::SP2);
    crate::view_widgets::notice(ui, crate::view_widgets::Tone::Warn, |ui| {
        ui.set_width(ui.available_width());
        ui.label(theme::strong("Sign-in needed"));
        ui.label(theme::muted(
            ui,
            "Open the model's page, accept its terms, then paste a Hugging Face token (it is saved only on this computer).",
        ));
        if !url.is_empty() && ui.button("Open its page").clicked() {
            actions.push(Action::Audio(AudioAction::Picker(PickerAction::OpenPage(
                url.clone(),
            ))));
        }
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut state.audio.picker.token_input)
                    .password(true)
                    .hint_text("hf_...")
                    .desired_width((ui.available_width() - 70.0).max(80.0)),
            );
            if ui.add(theme::primary_button(ui, "Save")).clicked()
                && let Some(action) = state.request_save_token()
            {
                actions.push(action);
                state.audio.picker.sign_in_for = None;
            }
        });
    });
}

fn size_text(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

pub(crate) fn vram_text(mb: u32) -> String {
    if mb >= 1024 {
        format!("{:.1} GB", mb as f32 / 1024.0)
    } else {
        format!("{mb} MB")
    }
}
