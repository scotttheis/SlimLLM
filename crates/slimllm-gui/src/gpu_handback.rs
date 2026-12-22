//! Visible GPU handoffs between Chat, Audio and Images.

use eframe::egui::{self, RichText};
use slimllm_core::engine::lease::Owner;

use crate::image_state::ImageAction;
use crate::state::{Action, GuiState, Tool};
use crate::theme;

pub(crate) const PICTURE_RUNNING: &str =
    "A picture is being made. Wait for it, or press Stop in Images.";
pub(crate) const PICTURE_LOADED: &str = "The picture model is loaded. Press Release to chat.";

pub(crate) fn release_id() -> egui::Id {
    egui::Id::unique("gpu-release")
}

#[cfg(feature = "audio")]
pub(crate) fn release_error_id() -> egui::Id {
    egui::Id::unique("gpu-release-error")
}

struct GpuConflict<'a> {
    owner: Option<Owner>,
    model: Option<&'a str>,
    local: bool,
}

impl GuiState {
    fn gpu_conflict(&self, tool: Tool) -> Option<GpuConflict<'_>> {
        #[cfg(feature = "audio")]
        {
            if tool == Tool::Audio && self.audio.device != slimllm_audio::traits::Device::Gpu {
                return None;
            }
            if let Some(lease) = &self.audio.lease {
                let owner = Owner::from_str(&lease.owner);
                let local = lease.pid == std::process::id();
                let same_tool = matches!(
                    (tool, owner),
                    (Tool::Images, Some(Owner::Images)) | (Tool::Audio, Some(Owner::Audio))
                );
                return (!(same_tool && local)).then_some(GpuConflict {
                    owner,
                    model: Some(&lease.model),
                    local,
                });
            }
        }
        if tool != Tool::Images && self.pictures_hold_card().is_some() {
            return Some(GpuConflict {
                owner: Some(Owner::Images),
                model: self.image.chosen_model.as_deref(),
                local: true,
            });
        }
        if tool == Tool::Images && self.image.elsewhere {
            return Some(GpuConflict {
                owner: Some(Owner::Images),
                model: self.image.chosen_model.as_deref(),
                local: false,
            });
        }
        None
    }

    pub(crate) fn image_gpu_blocked(&self) -> Option<&'static str> {
        self.gpu_conflict(Tool::Images)
            .map(|_| "Release the model using the GPU first.")
    }

    #[cfg(feature = "audio")]
    pub(crate) fn audio_gpu_blocked(&self) -> Option<&'static str> {
        self.gpu_conflict(Tool::Audio)
            .map(|_| "Release the model using the GPU first.")
    }

    /// Why Chat cannot use the graphics card because of Images; None when it can.
    pub(crate) fn pictures_hold_card(&self) -> Option<&'static str> {
        use slimllm_image::ops_types::State as ImageStatusState;
        let status = &self.image.status;
        if status.state == ImageStatusState::Working {
            return Some(PICTURE_RUNNING);
        }
        let held = status.holds_gpu
            || status.loaded
            || status.state != ImageStatusState::Idle
            || self.own_images_lease();
        held.then_some(PICTURE_LOADED)
    }

    /// Why Chat's Send is disabled; None when pressing it works.
    pub(crate) fn chat_send_blocked(&self) -> Option<String> {
        if self.setup.chat_engine_needs_setup() {
            return Some("Set up the Chat engine first.".into());
        }
        if self.model_list.folder_busy {
            return Some("Wait for the engine to finish refreshing the models.".into());
        }
        if let Some(reason) = self.pictures_hold_card() {
            return Some(reason.into());
        }
        #[cfg(feature = "audio")]
        if let Some(reason) = self.chat_lease_reason() {
            return Some(reason);
        }
        None
    }

    /// The lease this window's own Images wrote.
    pub(crate) fn own_images_lease(&self) -> bool {
        #[cfg(feature = "audio")]
        {
            use slimllm_core::engine::lease::Owner;
            self.audio.lease.as_ref().is_some_and(|lease| {
                lease.owner == Owner::Images.as_str() && lease.pid == std::process::id()
            })
        }
        #[cfg(not(feature = "audio"))]
        {
            false
        }
    }
}

pub(crate) fn release_banner(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let conflict = state.gpu_conflict(state.tool);
    let image_lease_error = state.tool == Tool::Images
        && state
            .image
            .error
            .as_deref()
            .is_some_and(is_lease_conflict_error);
    if conflict.is_none() && !image_lease_error {
        return;
    }
    let details = conflict.map(|conflict| {
        (
            conflict.owner,
            conflict.model.map(str::to_owned),
            conflict.local,
        )
    });
    egui::Panel::top("gpu-handoff")
        .resizable(false)
        .show_separator_line(false)
        .frame(
            theme::canvas_frame(ui)
                .inner_margin(egui::Margin::symmetric(theme::SP4 as i8, theme::SP3 as i8)),
        )
        .show(ui, |ui| {
            crate::view_widgets::notice(ui, crate::view_widgets::Tone::Warn, |ui| {
                ui.set_min_width(ui.available_width());
                let Some((owner, model, local)) = details else {
                    ui.label(theme::title("The GPU was busy"));
                    ui.label("Try again once the GPU is free.");
                    return;
                };
                let owner_name = owner.map_or("another SlimLLM tool", Owner::name);
                ui.label(theme::title(format!("The GPU is in use by {owner_name}")));
                if let Some(model) = &model {
                    ui.label(model);
                }
                let can_release_here = local
                    && owner.is_some()
                    && (owner != Some(Owner::Audio) || cfg!(feature = "audio"));
                if !can_release_here {
                    ui.label("Release the model in the SlimLLM window or session that loaded it.");
                    return;
                }
                let blocked = match owner {
                    Some(Owner::Images) => match state.image.status.state {
                        slimllm_image::ops_types::State::Working => Some(PICTURE_RUNNING),
                        slimllm_image::ops_types::State::Releasing => {
                            Some("Releasing the Images model…")
                        }
                        _ if state.own_images_lease() => None,
                        _ => state.image.unload_blocked(),
                    },
                    #[cfg(feature = "audio")]
                    Some(Owner::Audio) => crate::audio_guard::blocked_reason(
                        &state.audio,
                        crate::audio_guard::GuardedOperation::LoadOrUnload,
                    ),
                    _ => None,
                };
                if let Some(reason) = blocked {
                    ui.label(reason);
                }
                let label = format!("Release {owner_name} model");
                let release = ui.add_enabled(blocked.is_none(), theme::primary_button(ui, label));
                ui.interact(release.rect, release_id(), egui::Sense::hover());
                if release.clicked() {
                    match owner {
                        Some(Owner::Images) => actions.push(Action::Image(ImageAction::Unload)),
                        #[cfg(feature = "audio")]
                        Some(Owner::Audio) => actions.extend(state.audio.request_release()),
                        _ => {}
                    }
                }
                if owner == Some(Owner::Images)
                    && let Some(error) = &state.image.error
                {
                    ui.label(RichText::new(error).color(theme::colors(ui).danger));
                }
                #[cfg(feature = "audio")]
                if owner == Some(Owner::Audio)
                    && let Some(error) = &state.audio.error
                {
                    let response = ui.label(RichText::new(error).color(theme::colors(ui).danger));
                    ui.interact(response.rect, release_error_id(), egui::Sense::hover());
                }
            });
        });
}

pub(crate) fn is_lease_conflict_error(message: &str) -> bool {
    message.starts_with("GPU held by ")
}

/// Only a confirmed Images action can take the GPU from a loaded Chat model.
pub(crate) fn confirm_images_handoff(
    ctx: &egui::Context,
    state: &mut GuiState,
    actions: &mut Vec<Action>,
) {
    if state.tool != Tool::Images {
        state.image.confirm_gpu_action = None;
        return;
    }
    let held = state.image_gpu_blocked().is_some();
    let chat_model = state
        .model_list
        .models
        .iter()
        .find(|model| matches!(model.status.as_deref(), Some("loaded" | "loading")))
        .map(|model| model.id.clone());
    let needs_confirmation =
        !state.image.status.holds_gpu && !state.own_images_lease() && chat_model.is_some();
    actions.retain(|action| {
        let Action::Image(
            image_action @ (ImageAction::Load
            | ImageAction::Send
            | ImageAction::Retry { .. }
            | ImageAction::Upscale { .. }
            | ImageAction::Improve { .. }),
        ) = action
        else {
            return true;
        };
        if held {
            return false;
        }
        if needs_confirmation {
            state.image.confirm_gpu_action = Some(image_action.clone());
            return false;
        }
        true
    });
    let Some(action) = state.image.confirm_gpu_action.clone() else {
        return;
    };
    if held {
        state.image.confirm_gpu_action = None;
        return;
    }
    let mut proceed = false;
    let mut cancel = false;
    let modal = crate::view_dialog::modal(ctx, egui::Id::unique("images-confirm-gpu-handoff"));
    let response = modal.show(ctx, |ui| {
        ui.set_max_width(480.0);
        crate::view_dialog::heading(ui, "Release the Chat model?");
        if let Some(model) = chat_model {
            ui.label(format!(
                "Images needs the GPU. SlimLLM will unload {model} from Chat."
            ));
        }
        let streaming = state.streaming.is_some();
        if streaming {
            ui.label("Wait for the Chat answer to finish before continuing.");
        }
        ui.add_space(theme::SP3);
        ui.horizontal(|ui| {
            cancel = ui.button("Cancel").clicked();
            let release = ui.add_enabled(
                !streaming,
                theme::primary_button(ui, "Release and continue"),
            );
            #[cfg(test)]
            ui.interact(
                release.rect,
                confirm_images_release_id(),
                egui::Sense::hover(),
            );
            proceed = release.clicked();
        });
    });
    if proceed {
        state.image.confirm_gpu_action = None;
        actions.push(Action::Image(action));
    } else if cancel || response.should_close() {
        state.image.confirm_gpu_action = None;
    }
}

#[cfg(test)]
fn confirm_images_release_id() -> egui::Id {
    egui::Id::unique("images-confirm-release")
}

#[cfg(test)]
#[path = "gpu_handback_tests.rs"]
mod tests;
