//! The Voice section of the right bar (task 8.28) and the microphone indicator by the input box.
//! Everything it changes goes through [`crate::voice_state::VoiceGui`], which queues commands for
//! the runtime; drawing never touches an engine.

use eframe::egui::{self, ComboBox, ProgressBar, RichText};
use slimllm_voice::runtime::VoiceState;

use crate::state::{Action, GuiState};
use crate::theme;
use crate::view_widgets::Toggle;
use crate::voice_state::state_line;

const DEFAULT_VOICE: &str = "(default voice)";
const DEFAULT_DEVICE: &str = "(system default)";
const SCRIPT: &str = "fetch-voice-models";

pub fn voice_section(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.voice.available {
        return;
    }
    ui.add_space(theme::SP2);
    ui.separator();
    ui.add_space(theme::SP1);
    let mut on = state.voice.is_on() || state.voice.getting;
    ui.horizontal(|ui| {
        if ui
            .add(Toggle::new(&mut on, "Voice"))
            .on_hover_text("Talk to the AI and let it talk back. Turning it off frees the models.")
            .changed()
        {
            actions.extend(state.voice_switch(on));
        }
    });
    if let Some(shown) = state.voice.ui.clone() {
        running_controls(ui, state, &shown);
    }
    let danger = theme::colors(ui).danger;
    if state.voice.getting
        && let Some(word) = state.voice_progress_word()
    {
        ui.label(theme::muted(ui, word));
    }
    crate::view_voice_models::voice_models(ui, state, actions);
    let hub = state.hub.available;
    for hint in state.voice.missing.clone() {
        if hub && hint.contains(SCRIPT) {
            continue;
        }
        ui.add(egui::Label::new(RichText::new(hint).size(theme::TEXT_SMALL).color(danger)).wrap());
    }
}

fn running_controls(ui: &mut egui::Ui, state: &mut GuiState, shown: &crate::voice_state::VoiceUi) {
    let enabled = state.voice.toggles_enabled();
    ui.horizontal_wrapped(|ui| {
        let mut listen = state.voice.prefs.listen;
        if ui
            .add_enabled(enabled, Toggle::new(&mut listen, "Listen"))
            .on_hover_text("Hear you through the microphone")
            .changed()
        {
            state.voice.set_listen(listen);
        }
        let mut speak = state.voice.prefs.speak;
        if ui
            .add_enabled(enabled, Toggle::new(&mut speak, "Speak"))
            .on_hover_text("Read the AI's answers out loud")
            .changed()
        {
            state.voice.set_speak(speak);
        }
    });
    voice_picker(ui, state, enabled);
    state_row(ui, shown, state.voice.prefs.listen);
    settings(ui, state);
}

fn voice_picker(ui: &mut egui::Ui, state: &mut GuiState, enabled: bool) {
    // An avatar's voice is chosen in one place only: with its personality.
    let avatars = state.tool == crate::state::Tool::Assistant && state.avatar.chosen.is_some();
    let current = if state.voice.prefs.voice.is_empty() {
        DEFAULT_VOICE.to_string()
    } else {
        state.voice.prefs.voice.clone()
    };
    let mut chosen: Option<String> = None;
    ui.horizontal_wrapped(|ui| {
        if avatars {
            let now = state.voice.speaking_voice();
            ui.label(if now.is_empty() { DEFAULT_VOICE } else { now })
                .on_hover_text("Choose the avatar's voice under Personality, Edit.");
        } else {
            ui.add_enabled_ui(enabled, |ui| {
                ComboBox::from_id_salt("voice-picker")
                    .width((ui.available_width() - 140.0).max(80.0))
                    .truncate()
                    .selected_text(current.as_str())
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(state.voice.prefs.voice.is_empty(), DEFAULT_VOICE)
                            .clicked()
                        {
                            chosen = Some(String::new());
                        }
                        for name in &state.voice.voices {
                            let selected = state.voice.prefs.voice == *name;
                            if ui.selectable_label(selected, name).clicked() {
                                chosen = Some(name.clone());
                            }
                        }
                    });
            });
        }
        let can_preview = enabled && state.voice.prefs.speak;
        if ui
            .add_enabled(can_preview, egui::Button::new("Preview"))
            .on_hover_text("Hear this voice")
            .on_disabled_hover_text("Turn Speak on and wait for the models to load.")
            .clicked()
        {
            state.voice_preview();
        }
        if ui
            .add_enabled(!state.voice.adding, egui::Button::new("Folder"))
            .on_hover_text(
                "Add your own voices: choose a folder with voice files or .wav samples. \
                 Choose it again after adding new ones.",
            )
            .clicked()
        {
            state.voice_choose_folder();
        }
    });
    if let Some(name) = chosen {
        state.voice.set_voice(&name);
    }
    if avatars {
        let own = "The avatar's voice is chosen under Personality, Edit.";
        ui.add(egui::Label::new(theme::muted(ui, own)).wrap());
    }
    if !state.voice.folder_note.is_empty() {
        ui.add(egui::Label::new(theme::muted(ui, state.voice.folder_note.clone())).wrap());
    }
}

fn state_row(ui: &mut egui::Ui, shown: &crate::voice_state::VoiceUi, listening: bool) {
    let colors = theme::colors(ui);
    let color = match &shown.state {
        VoiceState::Error(_) => colors.danger,
        VoiceState::Hearing | VoiceState::Speaking => colors.ok,
        _ => colors.muted,
    };
    ui.add(
        egui::Label::new(
            RichText::new(state_line(&shown.state))
                .size(theme::TEXT_SMALL)
                .color(color),
        )
        .wrap(),
    );
    if listening && matches!(shown.state, VoiceState::Listening | VoiceState::Hearing) {
        ui.add(
            ProgressBar::new(shown.level.clamp(0.0, 1.0))
                .desired_height(6.0)
                .fill(colors.ok),
        );
    }
    if let Some(error) = &shown.error {
        ui.add(
            egui::Label::new(
                RichText::new(error)
                    .size(theme::TEXT_SMALL)
                    .color(colors.danger),
            )
            .wrap(),
        );
    }
}

fn settings(ui: &mut egui::Ui, state: &mut GuiState) {
    let open = state.voice.ui.as_ref().is_some_and(|u| u.settings_open);
    let header = egui::CollapsingHeader::new("Voice settings")
        .id_salt("voice-settings")
        .default_open(open)
        .show(ui, |ui| {
            let mut auto = state.voice.prefs.auto_send;
            if ui
                .add(Toggle::new(&mut auto, "Send what I say automatically"))
                .on_hover_text("Off: it goes into the message box so you can check it first.")
                .changed()
            {
                state.voice.set_auto_send(auto);
            }
            device_picker(
                ui,
                "Microphone",
                "voice-input-device",
                &state.voice.input_devices.clone(),
                &mut state.voice.prefs.input_device,
            );
            device_picker(
                ui,
                "Speakers",
                "voice-output-device",
                &state.voice.output_devices.clone(),
                &mut state.voice.prefs.output_device,
            );
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Label::new("Pause that ends a sentence").wrap());
                let mut ms = if state.voice.prefs.silence_ms == 0 {
                    700
                } else {
                    state.voice.prefs.silence_ms
                };
                if ui
                    .add(
                        egui::DragValue::new(&mut ms)
                            .range(100..=5000)
                            .suffix(" ms"),
                    )
                    .changed()
                {
                    state.voice.prefs.silence_ms = ms;
                }
            });
            ui.add(
                egui::Label::new(theme::muted(
                    ui,
                    "Devices and pause apply the next time Voice is turned on.",
                ))
                .wrap(),
            );
        });
    if let Some(shown) = state.voice.ui.as_mut() {
        shown.settings_open = header.fully_open();
    }
}

fn device_picker(ui: &mut egui::Ui, label: &str, id: &str, names: &[String], chosen: &mut String) {
    ui.label(theme::muted(ui, label));
    let shown = if chosen.is_empty() {
        DEFAULT_DEVICE.to_string()
    } else {
        chosen.clone()
    };
    ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .truncate()
        .selected_text(shown)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(chosen.is_empty(), DEFAULT_DEVICE)
                .clicked()
            {
                chosen.clear();
            }
            for name in names {
                if ui.selectable_label(chosen == name, name).clicked() {
                    *chosen = name.clone();
                }
            }
        });
}

/// A small dot and word by the input box while Voice is on: what the microphone is doing.
pub fn mic_indicator(ui: &mut egui::Ui, state: &GuiState) {
    let Some(shown) = state.voice.ui.as_ref() else {
        return;
    };
    let colors = theme::colors(ui);
    let (color, text) = match &shown.state {
        VoiceState::Hearing => (colors.ok, "Hearing you".to_string()),
        VoiceState::Listening => (colors.ok, "Mic on".to_string()),
        VoiceState::Speaking => (colors.accent, "Speaking".to_string()),
        VoiceState::Error(_) => (colors.danger, "Voice problem".to_string()),
        VoiceState::Loading => (colors.muted, "Voice loading".to_string()),
        other => (colors.muted, state_line(other)),
    };
    ui.horizontal(|ui| {
        // Drawn, not a text dot: the app's font has no round bullet.
        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, color);
        ui.label(theme::muted(ui, text));
    });
}
