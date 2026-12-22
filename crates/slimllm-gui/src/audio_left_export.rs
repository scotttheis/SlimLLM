//! The lower half of Audio's left bar: book name, export, live stream and the two pauses.

use std::time::Duration;

use eframe::egui::{self, Sense, Slider, vec2};
use slimllm_core::audio_config::ExportFormat;

use crate::audio_book_view::book_name_id;
use crate::audio_gen::{ExportState, format_label};
use crate::audio_gen_view::{
    export_button_id, export_format_id, line_gap_id, live_stream_id, sentence_gap_id,
};
use crate::audio_metal::{Icon, Metal, Tone, metal_button};
use crate::state::{Action, GuiState};
use crate::theme;

pub fn lower_section(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.add_space(theme::SP2);
    book_name(ui, state);
    export_row(ui, state, actions);
    live_stream(ui, state, actions);
    ui.add_space(theme::SP2);
    pause_sliders(ui, state);
}

fn book_name(ui: &mut egui::Ui, state: &mut GuiState) {
    ui.horizontal(|ui| {
        ui.label("Book Name:");
        let enabled = state.audio.book.session.is_some() && !state.audio.book.importing;
        let name = ui.add_enabled(
            enabled,
            egui::TextEdit::singleline(&mut state.audio.book.book_name_text)
                .id(book_name_id())
                .desired_width(ui.available_width()),
        );
        if name.changed() {
            let text = state.audio.book.book_name_text.clone();
            state.audio.book.edit_book_name(&text);
        }
    });
}

fn export_row(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let format_enabled = !state.audio.generation.exporting() && !state.audio.generating;
    let combo = egui::ComboBox::from_id_salt(export_format_id())
        .selected_text(format_label(state.audio.generation.export_format))
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for format in [ExportFormat::Mp3, ExportFormat::M4b] {
                ui.add_enabled_ui(format_enabled, |ui| {
                    ui.selectable_value(
                        &mut state.audio.generation.export_format,
                        format,
                        format_label(format),
                    );
                });
            }
        });
    ui.interact(combo.response.rect, export_format_id(), Sense::hover());

    let enabled = match state.audio.generation.export_state {
        ExportState::Idle => !state.audio.generating && !state.audio.busy,
        ExportState::Choosing | ExportState::Exporting => true,
        ExportState::Cancelling => false,
    };
    let blocked = if state.audio.generating {
        "Pause generation first"
    } else {
        "Wait for the current Audio operation"
    };
    let label = state.audio.generation.export_label();
    let export = metal_button(
        ui,
        Metal::new(&label, Tone::Blue, Icon::Export)
            .size(vec2(0.0, 42.0))
            .mode(match state.audio.generation.export_state {
                ExportState::Exporting => crate::theme::Mode::Active,
                ExportState::Cancelling => crate::theme::Mode::Danger,
                ExportState::Idle | ExportState::Choosing => crate::theme::Mode::Idle,
            }),
        enabled,
    )
    .on_disabled_hover_text(blocked);
    ui.interact(export.rect, export_button_id(), Sense::hover());
    if export.clicked()
        && let Some(action) = state.audio.request_export_dialog()
    {
        actions.push(action);
    }
}

fn live_stream(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let streaming = state.audio.generation.live_streaming;
    let mut spec = Metal::new("Live Stream", Tone::Blue, Icon::Live).size(vec2(0.0, 42.0));
    if streaming {
        spec = spec.glow(0.35 + 0.65 * (ui.input(|input| input.time) * 4.0).sin().abs() as f32);
        ui.ctx().request_repaint_after(Duration::from_millis(80));
    }
    let response = metal_button(ui, spec, true);
    ui.interact(response.rect, live_stream_id(), Sense::hover());
    if response.clicked()
        && let Some(action) = state.audio.request_live_stream()
    {
        actions.push(action);
    }
}

fn pause_sliders(ui: &mut egui::Ui, state: &mut GuiState) {
    let enabled = state.audio.book.session.is_some();
    ui.label("Pause Between Lines (s)");
    let mut seconds = state.audio.book.pause_line_seconds;
    let response = ui.add_enabled(
        enabled,
        Slider::new(&mut seconds, 0.0..=5.0)
            .step_by(0.1)
            .trailing_fill(true),
    );
    ui.interact(response.rect, line_gap_id(), Sense::hover());
    if response.changed() {
        let sentence = state.audio.book.pause_sentence_seconds;
        if let Err(error) = state.audio.book.set_pause_gaps_seconds(seconds, sentence) {
            state.audio.book.message = Some(error);
        }
    }
    ui.label("Pause Between Sentences (s)");
    let mut seconds = state.audio.book.pause_sentence_seconds;
    let response = ui.add_enabled(
        enabled,
        Slider::new(&mut seconds, 0.0..=5.0)
            .step_by(0.1)
            .trailing_fill(true),
    );
    ui.interact(response.rect, sentence_gap_id(), Sense::hover());
    if response.changed() {
        let line = state.audio.book.pause_line_seconds;
        if let Err(error) = state.audio.book.set_pause_gaps_seconds(line, seconds) {
            state.audio.book.message = Some(error);
        }
    }
}
