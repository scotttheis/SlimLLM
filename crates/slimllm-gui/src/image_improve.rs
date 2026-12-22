//! Improve in the window: the gate, the button, the typed phrases, and the first-use
//! download of the Improve model.

use std::sync::Arc;

use eframe::egui::{self, Button};
use slimllm_image::error::ImageError;
use slimllm_image::ops_types::State;
use slimllm_image::store_types::{Turn, TurnKind};

use crate::backend::Backend;
use crate::hub_state::{HubAction, HubReply};
use crate::image_backend::{ImageBackend, ImageReply, show_started};
use crate::image_cards::{button, card_button_id};
use crate::image_state::{ImageAction, ImageState};
use crate::state::{Action, GuiState, Reply};
use crate::theme;

/// The hub id of the Improve model.
pub(crate) const MODEL_ID: &str = "qwen-image-2.1-omni-improve";
/// The note while the first use downloads the model.
pub(crate) const DOWNLOADING: &str = "Downloading the Improve model (14 GB) the first time…";
const PHRASES: [&str; 3] = ["improve the image", "improve it", "make it better quality"];

/// An Improve that waits for the model to be downloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub conversation: String,
    pub turn: Option<String>,
}

/// Whether the card (its total memory in MiB) is big enough for Improve.
pub(crate) fn big_enough(total_mib: Option<u64>) -> bool {
    total_mib.is_some_and(|mib| mib >= u64::from(slimllm_image::IMPROVE_MIN_TOTAL_MIB))
}

fn is_phrase(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    let text = text.trim_end_matches(['.', '!']).trim_end();
    PHRASES.contains(&text)
}

impl ImageState {
    /// Send was pressed on a typed "improve it": clears the box and returns what to do
    /// instead. `None` sends the text as a prompt.
    pub(crate) fn take_improve_phrase(&mut self) -> Option<ImageAction> {
        if !self.improve_ok
            || self.status.state != State::Idle
            || !self.remembers()
            || !is_phrase(&self.input)
        {
            return None;
        }
        self.input.clear();
        Some(ImageAction::Improve { turn: None })
    }
}

/// The Improve button of a finished picture, disabled while Retry would not work.
pub(crate) fn improve_button(
    ui: &mut egui::Ui,
    state: &ImageState,
    turn: &Turn,
    actions: &mut Vec<Action>,
) {
    if !state.improve_ok {
        return;
    }
    let id = card_button_id("Improve", &turn.id);
    let clicked = button(ui, Button::new("Improve"), id, true)
        .on_hover_text("Make a better-quality version of this picture below it (about 2 minutes)")
        .clicked();
    if clicked {
        actions.push(Action::Image(ImageAction::Improve {
            turn: Some(turn.id.clone()),
        }));
    }
}

/// What an Improve turn's card says above its picture.
pub(crate) fn label(ui: &mut egui::Ui, turn: &Turn) {
    if turn.kind == TurnKind::Improve {
        ui.label(theme::muted(ui, "Improved"));
    }
}

impl ImageBackend {
    /// Reads the card's size off the window's thread; only a big enough card is reported.
    pub(crate) fn check_improve_card(&self) {
        let (tx, total) = (self.tx.clone(), self.gpu_total);
        self.rt.spawn_blocking(move || {
            if big_enough(total()) {
                tx.send(0, Reply::Image(ImageReply::ImproveOk));
            }
        });
    }

    /// Improves the picture of `turn` (`None`: the latest). With `may_download`, a missing
    /// model is asked for instead of shown as an error.
    pub(crate) fn improve(
        &self,
        state: &mut GuiState,
        conversation: String,
        turn: Option<String>,
        may_download: bool,
    ) {
        state.image.error = None;
        let (images, open) = (Arc::clone(&self.images), Arc::clone(&self.open_id));
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let check = Arc::clone(&images);
            let ready = tokio::task::spawn_blocking(move || check.improve_ready())
                .await
                .unwrap_or_else(|error| Err(ImageError::BadRequest(error.to_string())));
            let result = match ready {
                Ok(()) => images.improve(&conversation, turn.as_deref()).await,
                Err(ImageError::NeedsImproveModel) if may_download => {
                    let pending = Pending { conversation, turn };
                    tx.send(0, Reply::Image(ImageReply::NeedsImproveModel(pending)));
                    return;
                }
                Err(error) => Err(error),
            };
            let reply = match result {
                Ok(started) => show_started(&images, &open, started),
                Err(error) => ImageReply::Failed {
                    message: error.to_string(),
                    restore: None,
                },
            };
            tx.send(0, Reply::Image(reply));
        });
    }
}

impl Backend {
    /// Starts the download of the Improve model and remembers what to do after it.
    pub(crate) fn download_improve(&mut self, state: &mut GuiState, pending: Pending) {
        state.image.improve_pending = Some(pending);
        state.image.notice = Some(DOWNLOADING.to_owned());
        self.perform(state, Action::Hub(HubAction::Get(MODEL_ID.to_owned())));
        // An engine that is not the app's own answers at once: there is no download.
        if !state.hub.downloading.contains_key(MODEL_ID) {
            drop_pending(state, state.hub.last_error.clone());
        }
    }

    /// Runs or drops the waiting Improve when the model's download ends.
    pub(crate) fn after_improve_download(&mut self, state: &mut GuiState, reply: &HubReply) {
        let HubReply::DownloadFinished { id, result } = reply else {
            return;
        };
        if id != MODEL_ID || state.image.improve_pending.is_none() {
            return;
        }
        match result {
            Ok(_) => {
                let Some(pending) = state.image.improve_pending.take() else {
                    return;
                };
                clear_note(state);
                if let Some(image) = self.image_backend.as_ref() {
                    image.improve(state, pending.conversation, pending.turn, false);
                }
            }
            Err(error) => drop_pending(state, Some(error.to_string())),
        }
    }
}

fn drop_pending(state: &mut GuiState, error: Option<String>) {
    state.image.improve_pending = None;
    clear_note(state);
    state.image.error = error;
}

fn clear_note(state: &mut GuiState) {
    if state.image.notice.as_deref() == Some(DOWNLOADING) {
        state.image.notice = None;
    }
}

#[cfg(test)]
#[path = "image_improve_tests.rs"]
mod tests;
