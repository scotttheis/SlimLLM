//! Audio model actions: Load, Unload, Refresh and Folder.

use eframe::egui::{self, Button};

use crate::audio_picker::PickerAction;
use crate::audio_state::AudioAction;
use crate::models::NextStep;
use crate::state::{Action, GuiState};
use crate::theme;
use crate::view_widgets::next_step_button;

pub(crate) fn load_id() -> egui::Id {
    egui::Id::unique("audio-load")
}

pub(crate) fn unload_id() -> egui::Id {
    egui::Id::unique("audio-unload")
}

fn refresh_id() -> egui::Id {
    egui::Id::unique("audio-model-refresh")
}

fn folder_id() -> egui::Id {
    egui::Id::unique("audio-model-folder")
}

/// Load / Unload, Refresh and Folder, matching Chat's four model controls.
pub(super) fn load_buttons(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let count = 4.0;
    let width = ((ui.available_width() - (count - 1.0) * theme::SP2) / count).floor();
    let size = egui::vec2(width, 26.0);
    ui.horizontal(|ui| {
        if let Some(action) = state.advance_audio_get() {
            actions.push(action);
        }
        let downloading = state
            .audio
            .selected_model
            .as_ref()
            .is_some_and(|id| state.hub.downloading.contains_key(id));
        let next = if downloading {
            Some(NextStep::Unload)
        } else {
            state.audio.next_step()
        };
        let load_blocked = if downloading {
            Some("The Audio model is downloading.")
        } else {
            state
                .audio_gpu_blocked()
                .or_else(|| state.audio.load_blocked())
        };
        let load = next_step_button(
            ui,
            load_blocked.is_none(),
            next == Some(NextStep::Load),
            "Load",
            size,
            load_id(),
        )
        .on_hover_text("Load the speech model into memory")
        .on_disabled_hover_text(load_blocked.unwrap_or_default());
        ui.interact(load.rect, load_id(), egui::Sense::hover());
        if load.clicked()
            && let Some(action) = state.request_audio_load()
        {
            actions.push(action);
        }
        let unload_blocked = if downloading {
            None
        } else {
            state.audio.unload_blocked()
        };
        let unload_label = if downloading { "Stop" } else { "Unload" };
        let unload = next_step_button(
            ui,
            unload_blocked.is_none(),
            next == Some(NextStep::Unload),
            unload_label,
            size,
            unload_id(),
        )
        .on_hover_text(if downloading {
            "Stop downloading the speech model"
        } else {
            "Free the speech model's memory"
        })
        .on_disabled_hover_text(unload_blocked.unwrap_or_default());
        ui.interact(unload.rect, unload_id(), egui::Sense::hover());
        if unload.clicked() {
            let action = if downloading {
                state.request_stop_audio_get()
            } else {
                state.audio.request_unload()
            };
            if let Some(action) = action {
                actions.push(action);
            }
        }

        let busy = state.audio.busy
            || state.audio.picker.downloading()
            || state
                .audio
                .selected_model
                .as_ref()
                .is_some_and(|id| state.hub.downloading.contains_key(id));
        let refresh = ui
            .add_enabled(!busy, Button::new("Refresh").min_size(size))
            .on_hover_text("Refresh installed speech models and rescan model folders");
        ui.interact(refresh.rect, refresh_id(), egui::Sense::hover());
        if refresh.clicked() {
            actions.push(Action::Audio(AudioAction::Picker(PickerAction::Refresh)));
            actions.push(Action::Hub(crate::hub_state::HubAction::Rescan(None)));
        }
        let folder = ui
            .add_enabled(!busy, Button::new("Folder...").min_size(size))
            .on_hover_text("Add a speech model folder; its files stay where they are");
        ui.interact(folder.rect, folder_id(), egui::Sense::hover());
        if folder.clicked() {
            actions.push(Action::Audio(AudioAction::Picker(PickerAction::AddOwn)));
        }
    });
}
