//! Audio generation widget ids, the progress colour and the Regenerate All confirmation.
//! The buttons themselves are drawn in the left bar (`audio_left`, `audio_left_export`).

use eframe::egui::{self, Color32, Sense};

use crate::audio_gen::ProgressColor;
use crate::state::{Action, GuiState};
use crate::theme;

pub(crate) fn generate_button_id(label: &str) -> egui::Id {
    egui::Id::unique(("audio-generate-button", label))
}

pub(crate) fn transport_button_id(label: &str) -> egui::Id {
    egui::Id::unique(("audio-transport-button", label))
}

macro_rules! fixed_id {
    ($function:ident, $value:literal) => {
        pub(crate) fn $function() -> egui::Id {
            egui::Id::unique($value)
        }
    };
}

fixed_id!(progress_id, "audio-generation-progress");
fixed_id!(transport_status_id, "audio-transport-status");
fixed_id!(export_button_id, "audio-export-button");
fixed_id!(export_format_id, "audio-export-format");
fixed_id!(line_gap_id, "audio-pause-between-lines");
fixed_id!(sentence_gap_id, "audio-pause-between-sentences");
fixed_id!(live_stream_id, "audio-live-stream");
fixed_id!(regenerate_modal_id, "audio-regenerate-all-modal");
fixed_id!(regenerate_confirm_id, "audio-regenerate-all-confirm");
fixed_id!(regenerate_cancel_id, "audio-regenerate-all-cancel");

pub(crate) fn progress_color(ui: &egui::Ui, state: &GuiState) -> Color32 {
    match state.audio.generation.progress_color() {
        ProgressColor::Preparing if ui.visuals().dark_mode => Color32::from_rgb(255, 190, 64),
        ProgressColor::Preparing => Color32::from_rgb(164, 105, 0),
        ProgressColor::Processing => theme::colors(ui).ok,
        ProgressColor::Neutral => theme::colors(ui).muted,
    }
}

pub fn regenerate_modal(ctx: &egui::Context, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.audio.generation.regenerate_confirmation {
        return;
    }
    let mut confirm = false;
    let mut cancel = false;
    let response = crate::view_dialog::modal(ctx, regenerate_modal_id()).show(ctx, |ui| {
        ui.set_max_width(440.0);
        let heading = crate::view_dialog::heading(ui, "Regenerate all lines?");
        ui.interact(heading.rect, regenerate_modal_id(), Sense::hover());
        ui.label("Existing generated audio for this book will be replaced.");
        use crate::view_dialog::Kind;
        let clicked = crate::view_dialog::buttons(
            ui,
            &[("Cancel", Kind::Plain), ("Regenerate All", Kind::Primary)],
        );
        ui.interact(clicked[1].rect, regenerate_confirm_id(), Sense::hover());
        confirm = clicked[1].clicked();
        ui.interact(clicked[0].rect, regenerate_cancel_id(), Sense::hover());
        cancel = clicked[0].clicked();
    });
    if confirm {
        if let Some(action) = state.audio.confirm_regenerate_all(true) {
            actions.push(action);
        }
    } else if cancel || response.should_close() {
        state.audio.cancel_regenerate_all();
    }
}

#[cfg(test)]
#[path = "audio_gen_view_tests.rs"]
mod tests;
