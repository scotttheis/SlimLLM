//! Images' Load, Unload, Refresh and Folder controls.

use eframe::egui::{self, Button};
use slimllm_core::models::{Availability, Kind};
use slimllm_image::ops_types::State as ImageStatusState;

use super::{chosen, installing, rows};
use crate::hub_state::HubAction;
use crate::image_state::{ImageAction, Missing};
use crate::setup_ui::SetupAction;
use crate::state::{Action, GuiState};
use crate::theme;
use crate::view_widgets::next_step_button;

pub(crate) fn load_id() -> egui::Id {
    egui::Id::unique("image-load")
}

pub(crate) fn unload_id() -> egui::Id {
    egui::Id::unique("image-unload")
}

pub(crate) fn refresh_id() -> egui::Id {
    egui::Id::unique("image-model-refresh")
}

pub(crate) fn folder_id() -> egui::Id {
    egui::Id::unique("image-model-folder")
}

fn load_blocked(state: &GuiState) -> Option<&'static str> {
    if state.streaming.is_some() {
        return Some("An answer is being written. Stop it first.");
    }
    if state.setup.running {
        return Some("Wait until the current installation is done.");
    }
    if installing(state) {
        return Some("Wait until the current download is done.");
    }
    if let Some(reason) = state.image_gpu_blocked() {
        return Some(reason);
    }
    match state.image.load_blocked() {
        Some("Install what is missing first.") if can_start_install(state) => None,
        other => other,
    }
}

fn selected_row(state: &GuiState) -> Option<crate::image_state::ImageModel> {
    let rows = rows(state);
    let id = chosen(state, &rows)?;
    rows.into_iter().find(|row| row.id == id)
}

fn can_download_model(state: &GuiState, id: &str) -> bool {
    state.hub.available
        && state.hub.entries.iter().any(|entry| {
            entry.kind == Kind::Image
                && entry.id == id
                && matches!(
                    &entry.availability,
                    Availability::Download { .. } | Availability::NeedsTerms { .. }
                )
        })
}

fn can_start_install(state: &GuiState) -> bool {
    let missing = state.image.missing();
    let can_engine = missing.contains(&Missing::Engine) && state.setup.available;
    let can_cuda = missing.contains(&Missing::Cuda) && state.setup.audio_gpu_offer().is_some();
    let can_setup = can_engine || can_cuda;
    let can_model = missing.contains(&Missing::Model)
        && selected_row(state)
            .is_some_and(|model| !model.local && can_download_model(state, &model.id));
    can_setup || can_model
}

/// Load / Unload, with Refresh and Folder, matching Chat's four model controls.
pub(super) fn load_buttons(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if let Some(action) = advance_image_load(state) {
        actions.push(action);
    }
    let count = 4.0;
    let width = ((ui.available_width() - (count - 1.0) * theme::SP2) / count).floor();
    let size = egui::vec2(width, 26.0);
    ui.horizontal(|ui| {
        let downloading = selected_row(state)
            .filter(|row| state.hub.downloading.contains_key(&row.id))
            .map(|row| row.id);
        let load_off = load_blocked(state);
        let unload_off = if downloading.is_some() {
            None
        } else {
            state.image.unload_blocked()
        };
        let next_unload = downloading.is_some()
            || (unload_off.is_none() && state.image.status.state == ImageStatusState::Idle);
        let next_load = load_off.is_none() && !next_unload;
        let load = next_step_button(ui, load_off.is_none(), next_load, "Load", size, load_id())
            .on_hover_text("Install missing files, then load the picture model")
            .on_disabled_hover_text(load_off.unwrap_or_default());
        ui.interact(load.rect, load_id(), egui::Sense::hover());
        if load.clicked() {
            actions.extend(request_image_load(state));
        }

        let stop = downloading.is_some();
        let unload = next_step_button(
            ui,
            unload_off.is_none(),
            next_unload,
            if stop { "Stop" } else { "Unload" },
            size,
            unload_id(),
        )
        .on_hover_text(if stop {
            "Stop downloading the picture model"
        } else {
            "Free the picture model's memory"
        })
        .on_disabled_hover_text(unload_off.unwrap_or_default());
        ui.interact(unload.rect, unload_id(), egui::Sense::hover());
        if unload.clicked() {
            if let Some(id) = downloading {
                state.image.load_after_install = None;
                actions.push(Action::Hub(HubAction::Cancel(id)));
            } else {
                actions.push(Action::Image(ImageAction::Unload));
            }
        }

        let busy = state.setup.running
            || state.image.status.state != ImageStatusState::Idle
            || state.image.switching_model
            || installing(state);
        let refresh = ui
            .add_enabled(!busy, Button::new("Refresh").min_size(size))
            .on_hover_text("Refresh installed picture models and rescan model folders");
        ui.interact(refresh.rect, refresh_id(), egui::Sense::hover());
        if refresh.clicked() {
            state.hub.last_error = None;
            actions.push(Action::Image(ImageAction::Refresh));
            actions.push(Action::Hub(HubAction::Rescan(None)));
        }
        let folder = ui
            .add_enabled(!busy, Button::new("Folder...").min_size(size))
            .on_hover_text("Scan this folder and its subfolders for picture models");
        ui.interact(folder.rect, folder_id(), egui::Sense::hover());
        if folder.clicked() {
            actions.push(Action::Image(ImageAction::AddModel));
        }
    });
}

fn request_image_load(state: &mut GuiState) -> Vec<Action> {
    let Some(model) = selected_row(state) else {
        return Vec::new();
    };
    let missing = state.image.missing();
    if missing.is_empty() {
        return vec![Action::Image(ImageAction::Load)];
    }

    let engine = missing.contains(&Missing::Engine) && state.setup.available;
    let cuda = missing.contains(&Missing::Cuda) && state.setup.audio_gpu_offer().is_some();
    let setup_needed = missing.contains(&Missing::Engine) || missing.contains(&Missing::Cuda);
    let can_setup_all = (!missing.contains(&Missing::Engine) || engine)
        && (!missing.contains(&Missing::Cuda) || cuda);
    let downloading = state.hub.downloading.contains_key(&model.id);
    let get_model =
        missing.contains(&Missing::Model) && !model.local && can_download_model(state, &model.id);
    // The app starts the hub scan asynchronously. Keep this Load request alive if it is still
    // finding the built-in model, instead of installing the engine and silently dropping the
    // model download.
    let waiting_for_model_list =
        missing.contains(&Missing::Model) && !model.local && !state.hub.listed;
    let model_ready_on_completion =
        !missing.contains(&Missing::Model) || get_model || downloading || waiting_for_model_list;
    let can_load_after = (!setup_needed || can_setup_all) && model_ready_on_completion;
    if can_load_after {
        state.image.load_after_install = Some(model.id.clone());
    }

    let mut actions = Vec::new();
    state.image.error = None;
    if engine || cuda {
        state.setup.started_image();
        actions.push(Action::Setup(SetupAction::Images { engine, cuda }));
    }
    if get_model && !downloading {
        state.hub.last_error = None;
        actions.push(Action::Hub(HubAction::Get(model.id)));
    }
    actions
}

fn advance_image_load(state: &mut GuiState) -> Option<Action> {
    let id = state.image.load_after_install.clone()?;
    if state.image.chosen_model.as_deref() != Some(id.as_str()) {
        state.image.load_after_install = None;
        return None;
    }
    if state.hub.downloading.contains_key(&id) {
        return None;
    }
    if (state.setup.image_job && state.setup.error.is_some()) || state.hub.last_error.is_some() {
        if let Some(error) = state.hub.last_error.clone() {
            state.image.error = Some(error);
        }
        state.image.load_after_install = None;
        return None;
    }
    let missing = state.image.missing();
    if missing.contains(&Missing::Model) {
        if !state.hub.listed {
            return None;
        }
        if can_download_model(state, &id) {
            state.hub.last_error = None;
            return Some(Action::Hub(HubAction::Get(id)));
        }
        state.image.load_after_install = None;
        return None;
    }
    if state.setup.running || state.image_gpu_blocked().is_some() {
        return None;
    }
    if missing.is_empty() && state.image.load_blocked().is_none() {
        state.image.load_after_install = None;
        return Some(Action::Image(ImageAction::Load));
    }
    None
}
