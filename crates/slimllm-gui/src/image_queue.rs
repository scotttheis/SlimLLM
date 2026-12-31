//! Pictures that wait for their turn: Images makes one at a time, and what is queued while it
//! works starts by itself afterwards. The queue is only in memory.

use std::collections::VecDeque;
use std::time::Duration;

use eframe::egui::{self, Button, RichText};
use slimllm_image::error::ImageError;
use slimllm_image::ops_types::{SendRequest, State};

use crate::backend::Backend;
use crate::image_backend::ImageReply;
use crate::image_cards::button;
use crate::image_state::{ImageAction, ImageState};
use crate::state::{Action, GuiState};
use crate::theme;

/// How soon to look again when the worker was still busy.
const AGAIN: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, Default)]
pub(crate) struct ImageQueue {
    waiting: VecDeque<SendRequest>,
    /// It goes on only when Continue is pressed: starting failed, or the card was given back.
    pub(crate) paused: bool,
    /// The first one was handed to the worker, which has not answered yet.
    starting: bool,
}

impl ImageQueue {
    pub(crate) fn len(&self) -> usize {
        self.waiting.len()
    }

    pub(crate) fn push(&mut self, request: SendRequest) {
        self.waiting.push_back(request);
    }

    /// The model is unloaded: the queue must not load it again by itself.
    pub(crate) fn pause(&mut self) {
        self.paused = !self.waiting.is_empty();
    }

    fn remove(&mut self, index: usize) {
        self.waiting.remove(index);
        self.paused &= !self.waiting.is_empty();
    }

    pub(crate) fn take_next(&mut self) -> Option<SendRequest> {
        if self.starting {
            return None;
        }
        let next = self.waiting.pop_front()?;
        self.starting = true;
        self.paused = false;
        Some(next)
    }

    /// The worker's answer; one that could not start goes back to the front.
    pub(crate) fn answered(&mut self, failed: Option<(SendRequest, ImageError)>) -> Option<String> {
        self.starting = false;
        let (request, error) = failed?;
        self.waiting.push_front(request);
        if matches!(error, ImageError::Busy) {
            return None;
        }
        self.paused = true;
        Some(error.to_string())
    }
}

impl ImageState {
    /// Why the text in the box cannot be queued; None when it can.
    pub(crate) fn queue_blocked(&self) -> Option<&'static str> {
        if !self.enabled {
            Some("Pictures are not set up yet.")
        } else if self.input.trim().is_empty() {
            Some("Describe the picture first.")
        } else {
            None
        }
    }

    /// Queue was pressed: the box's message waits, and the box is free for the next one.
    pub(crate) fn enqueue(&mut self) {
        if self.queue_blocked().is_some() {
            return;
        }
        // Without a pick, what it builds on may still be made: found when its turn comes.
        let picked = self.picked_turn().map(|turn| turn.id.clone());
        let request = SendRequest {
            base: picked.filter(|_| !self.start_fresh),
            ..self.compose()
        };
        self.queue.push(request);
        self.error = None;
    }

    pub(crate) fn unqueue(&mut self, index: usize) {
        self.queue.remove(index);
    }
}

pub(crate) fn new_picture(prompt: &str) -> SendRequest {
    SendRequest {
        conversation: None,
        prompt: prompt.trim().to_owned(),
        attach: Vec::new(),
        base: None,
        size: None,
        fresh: false,
    }
}

impl GuiState {
    pub(crate) fn on_queue_reply(&mut self, failed: Option<(SendRequest, ImageError)>) {
        if let Some(message) = self.image.queue.answered(failed) {
            self.image.error = Some(message);
        }
    }

    /// The first picture in the queue may start now.
    fn queue_ready(&mut self) -> bool {
        let image = &self.image;
        if image.queue.len() == 0 || image.queue.paused || image.queue.starting {
            return false;
        }
        if image.status.state != State::Idle || image.switching_model {
            return false;
        }
        let chat_loaded = self
            .model_list
            .models
            .iter()
            .any(|m| matches!(m.status.as_deref(), Some("loaded" | "loading")));
        let holds = image.status.holds_gpu || self.own_images_lease();
        if self.image_gpu_blocked().is_some() || (chat_loaded && !holds) {
            // Taking the card from Chat or Audio is for the person to decide.
            self.image.queue.pause();
            return false;
        }
        true
    }
}

impl Backend {
    /// Starts the next waiting picture when the one before it is done; when to look again.
    pub fn image_queue_tick(&mut self, state: &mut GuiState) -> Option<Duration> {
        if !state.queue_ready() {
            return None;
        }
        self.image_backend.as_mut()?.start_queued(state);
        Some(AGAIN)
    }
}

impl crate::image_backend::ImageBackend {
    pub(crate) fn start_queued(&self, state: &mut GuiState) {
        let Some(request) = state.image.queue.take_next() else {
            return;
        };
        let images = std::sync::Arc::clone(&self.images);
        let (open, tx) = (std::sync::Arc::clone(&self.open_id), self.tx.clone());
        self.rt.spawn(async move {
            let failed = images.send(request.clone()).await.err();
            // The list and the conversation on screen, which stays the one it is.
            let shown = crate::image_backend::shown(&images, &open);
            tx.send(0, crate::state::Reply::Image(shown));
            let failed = failed.map(|error| (request, error));
            let reply = ImageReply::QueueStarted(failed.map(Box::new));
            tx.send(0, crate::state::Reply::Image(reply));
        });
    }
}

pub(crate) fn queue_id() -> egui::Id {
    egui::Id::unique("image-queue")
}

pub(crate) fn remove_id(index: usize) -> egui::Id {
    egui::Id::unique(("image-queue-remove", index))
}

pub(crate) fn go_id() -> egui::Id {
    egui::Id::unique("image-queue-continue")
}

/// Beside Stop, while a picture is made or the model loads.
pub(crate) fn queue_button(
    ui: &mut egui::Ui,
    image: &ImageState,
    actions: &mut Vec<Action>,
    enter: bool,
) {
    let blocked = image.queue_blocked();
    let hover = if image.current.is_some() {
        "Make this after the pictures before it, in this history. Press New first for a \
         separate one."
    } else {
        "Make this after the pictures before it, in a history of its own."
    };
    let queue = button(
        ui,
        theme::primary_button(ui, "Queue"),
        queue_id(),
        blocked.is_none(),
    )
    .on_hover_text(hover)
    .on_disabled_hover_text(blocked.unwrap_or_default());
    if queue.clicked() || (enter && blocked.is_none()) {
        actions.push(Action::Image(ImageAction::Enqueue));
    }
}

/// The waiting pictures, above the saved ones.
pub(crate) fn waiting_list(ui: &mut egui::Ui, image: &ImageState, actions: &mut Vec<Action>) {
    if image.queue.len() == 0 {
        return;
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Queue ({})", image.queue.len())).strong());
        if image.queue.paused {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let go = button(ui, Button::new("Continue"), go_id(), true)
                    .on_hover_text("The queue is waiting. Make its pictures now.");
                if go.clicked() {
                    actions.push(Action::Image(ImageAction::QueueGo));
                }
            });
        }
    });
    egui::ScrollArea::vertical()
        .id_salt("image-queue-list")
        .max_height(160.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (index, request) in image.queue.waiting.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let remove = button(ui, Button::new("×"), remove_id(index), true)
                            .on_hover_text("Take it out of the queue");
                        if remove.clicked() {
                            actions.push(Action::Image(ImageAction::Unqueue(index)));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(&request.prompt).truncate())
                                .on_hover_text(place(image, request));
                        });
                    });
                });
            }
        });
    ui.add_space(theme::SP2);
}

/// Which history a waiting picture goes to.
fn place(image: &ImageState, request: &SendRequest) -> String {
    let title = request.conversation.as_ref().and_then(|id| {
        let row = image.conversations.iter().find(|row| &row.id == id)?;
        Some(row.title.as_str())
    });
    match title {
        Some(title) => format!("{}\n\nGoes on in: {title}", request.prompt),
        None if request.conversation.is_some() => request.prompt.clone(),
        None => format!("{}\n\nStarts a new history", request.prompt),
    }
}

#[cfg(test)]
#[path = "image_queue_tests.rs"]
mod tests;
