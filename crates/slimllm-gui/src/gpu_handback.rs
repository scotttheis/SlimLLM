//! Chat and the picture model share the graphics card. Nothing is unloaded unless the
//! person asks: while Images holds the card, Chat waits for Release or Unload.

use crate::state::GuiState;

pub(crate) const PICTURE_RUNNING: &str =
    "A picture is being made. Wait for it, or press Stop in Images.";
pub(crate) const PICTURE_LOADED: &str = "The picture model is loaded. Press Release to chat.";

impl GuiState {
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

#[cfg(test)]
#[path = "gpu_handback_tests.rs"]
mod tests;
