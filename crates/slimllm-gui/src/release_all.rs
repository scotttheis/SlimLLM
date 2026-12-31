//! Tools > Release all models: frees the graphics card from whatever holds it, this
//! window's models or those another program loaded and never let go.

use eframe::egui::{self, Button};

use crate::image_state::ImageAction;
use crate::state::{Action, GuiState};
use crate::theme;

/// What the release outside this window came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Released {
    Done(String),
    /// Another running program holds the card; releasing needs the person's yes.
    Ask(String),
    Failed(String),
}

/// What the person is shown.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) enum Notice {
    #[default]
    None,
    Ask(String),
    Told(String),
}

pub(crate) fn menu_id() -> egui::Id {
    egui::Id::unique("release-all-models")
}

/// Why it cannot be pressed: this window's own work would be cut off.
fn blocked(state: &GuiState) -> Option<&'static str> {
    if state.streaming.is_some() {
        return Some("Wait for the answer to finish, or press Stop.");
    }
    if state.image.status.state == slimllm_image::ops_types::State::Working {
        return Some(crate::gpu_handback::PICTURE_RUNNING);
    }
    #[cfg(feature = "audio")]
    if state.audio.busy || state.audio.generating {
        return Some("Wait for the Audio work to finish.");
    }
    None
}

pub(crate) fn menu_item(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.separator();
    let blocked = blocked(state);
    let response = ui
        .add_enabled(
            blocked.is_none(),
            Button::new("Release all models").frame(false),
        )
        .on_hover_text("Free the graphics card, also from a model another program left loaded.")
        .on_disabled_hover_text(blocked.unwrap_or_default());
    ui.interact(response.rect, menu_id(), egui::Sense::hover());
    if response.clicked() {
        actions.extend(state.release_own_models());
        actions.push(Action::ReleaseAll { force: false });
        ui.close();
    }
}

impl GuiState {
    /// This window's Images and Audio models are unloaded by their own workers, in order.
    fn release_own_models(&mut self) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.image.status.holds_gpu || self.image.status.loaded && !self.image.elsewhere {
            actions.push(Action::Image(ImageAction::Unload));
        }
        #[cfg(feature = "audio")]
        {
            let own = self
                .audio
                .lease
                .as_ref()
                .is_some_and(|lease| lease.pid == std::process::id());
            if own && !self.own_images_lease() {
                actions.extend(self.request_audio_release());
            }
        }
        actions
    }

    #[cfg(feature = "audio")]
    fn request_audio_release(&mut self) -> Option<Action> {
        self.audio.request_release()
    }

    pub(crate) fn on_released(&mut self, released: Released) {
        self.ribbon.release = match released {
            Released::Ask(text) => Notice::Ask(text),
            Released::Done(text) | Released::Failed(text) => Notice::Told(text),
        };
    }
}

pub(crate) fn dialog(ctx: &egui::Context, state: &mut GuiState, actions: &mut Vec<Action>) {
    let (title, text, asking) = match &state.ribbon.release {
        Notice::None => return,
        Notice::Ask(text) => ("Release all models?", text.clone(), true),
        Notice::Told(text) => ("Release all models", text.clone(), false),
    };
    let mut yes = false;
    let mut close = false;
    let modal = crate::view_dialog::modal(ctx, egui::Id::unique("release-all-dialog"));
    let response = modal.show(ctx, |ui| {
        ui.set_max_width(480.0);
        crate::view_dialog::heading(ui, title);
        ui.label(text);
        ui.add_space(theme::SP3);
        ui.horizontal(|ui| {
            if asking {
                close = ui.button("Cancel").clicked();
                yes = ui
                    .add(theme::primary_button(ui, "Release anyway"))
                    .clicked();
            } else {
                close = ui.add(theme::primary_button(ui, "OK")).clicked();
            }
        });
    });
    if yes {
        actions.push(Action::ReleaseAll { force: true });
    }
    if yes || close || response.should_close() {
        state.ribbon.release = Notice::None;
    }
}

#[cfg(test)]
#[path = "release_all_tests.rs"]
mod tests;
