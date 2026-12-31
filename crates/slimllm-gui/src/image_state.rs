//! State and actions for Images. The backend and drawing are added by later cards.

use std::path::PathBuf;

use slimllm_image::Size;
use slimllm_image::ops::Ready;
use slimllm_image::ops_types::{SendRequest, State as ImageStatusState, Status};
use slimllm_image::store_types::{Conversation, Turn, TurnKind, TurnStatus};

/// The saved-conversation summary shown in Images' conversation list.
pub type ConversationRow = slimllm_image::store::Summary;

pub(crate) const MAX_ATTACHED: usize = 3;

#[derive(Clone, Debug, Default)]
pub struct ImageState {
    pub enabled: bool,
    pub conversations: Vec<ConversationRow>,
    pub current: Option<Conversation>,
    pub input: String,
    pub attached: Vec<PathBuf>,
    /// Folder of the last picture picked with Attach; the next one starts there. Not saved.
    pub attach_dir: Option<PathBuf>,
    pub size: Option<Size>,
    /// "Start from scratch" is ticked: the next message ignores the chat's memory.
    pub start_fresh: bool,
    /// What the last message was sent with, to put the tick back when sending fails.
    pub last_fresh: bool,
    /// The turn picked with "Edit this": the next message changes its picture.
    pub(crate) picked: Option<String>,
    /// The last message's pick, to put it back when sending fails.
    pub(crate) last_picked: Option<String>,
    pub status: Status,
    /// Another running SlimLLM program has the picture model loaded.
    pub elsewhere: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    /// The Images data folder; finished pictures are found under it. None until the backend sets it.
    pub images_dir: Option<PathBuf>,
    /// What is installed: the model, the engine program, NVIDIA's libraries.
    pub ready: Ready,
    /// The picture models this build knows (the built-in catalog); the right bar uses the
    /// model hub's list instead when it has one.
    pub models: Vec<ImageModel>,
    /// The picture model chosen in the right bar (kept in `gui_settings.json`).
    pub chosen_model: Option<String>,
    pub switching_model: bool,
    /// The selected model should load when its missing files and engine setup finish.
    pub(crate) load_after_install: Option<String>,
    /// The Images action waiting for approval to unload the Chat model.
    pub(crate) confirm_gpu_action: Option<ImageAction>,
    /// Bytes of the image engine download; 0 when there is none for this computer.
    pub engine_bytes: u64,
    /// The Output folder, as last read from the store.
    pub output: Option<PathBuf>,
    /// The window has copied everything since the copy warning was raised.
    pub warning_hidden: bool,
    /// Open the Tools menu on the next frame (screenshot runs).
    pub open_tools: bool,
    /// Open this conversation's row menu on the next frame (screenshot runs).
    pub open_row_menu: Option<String>,
    /// The conversation being renamed and the edited title.
    pub renaming: Option<(String, String)>,
    /// The window asking before something is deleted.
    pub confirm: Option<Confirm>,
    /// What to ask about once the Output folder has been picked.
    pub after_pick: Option<Doomed>,
    /// The graphics card is big enough for Improve (false until it has been read).
    pub improve_ok: bool,
    /// The Improve that runs when its model has been downloaded.
    pub(crate) improve_pending: Option<crate::image_improve::Pending>,
    /// The pictures that wait for their turn.
    pub(crate) queue: crate::image_queue::ImageQueue,
}

/// What a delete is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doomed {
    One { id: String, title: String },
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub what: Doomed,
    /// There is no Output folder yet: the window asks to pick one first.
    pub needs_folder: bool,
}

/// One picture model in the right bar's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageModel {
    pub id: String,
    pub name: String,
    /// Total download size.
    pub bytes: u64,
    pub installed: bool,
    pub local: bool,
}

/// A part Images needs that is not on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    Engine,
    Cuda,
    Model,
}

impl Missing {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Missing::Engine => "engine",
            Missing::Cuda => "NVIDIA libraries",
            Missing::Model => "model",
        }
    }
}

/// Keeps image-engine errors in the same plain wording across the prompt and right bar.
#[must_use]
pub fn point_to_bar(message: String) -> String {
    message
}

impl ImageState {
    /// The parts still missing, in the order they are installed.
    #[must_use]
    pub fn missing(&self) -> Vec<Missing> {
        let mut missing = Vec::new();
        if !self.ready.engine {
            missing.push(Missing::Engine);
        }
        if !self.ready.cuda {
            missing.push(Missing::Cuda);
        }
        if !self.ready.model {
            missing.push(Missing::Model);
        }
        missing
    }

    /// The note the prompt box shows while something is missing (None when all is there).
    #[must_use]
    pub fn ready_notice(&self) -> Option<String> {
        use slimllm_image::ImageError;
        if !self.ready.model {
            Some(ImageError::NeedsModel.to_string())
        } else if !self.ready.engine {
            Some(point_to_bar(ImageError::NeedsEngine.to_string()))
        } else {
            None
        }
    }

    /// Takes a new readiness reading; the prompt box's readiness note follows it.
    pub fn set_ready(&mut self, ready: Ready) {
        let old = self.ready_notice();
        self.ready = ready;
        let chosen = self
            .chosen_model
            .as_ref()
            .or_else(|| self.models.first().map(|m| &m.id))
            .cloned();
        if let Some(model) = self
            .models
            .iter_mut()
            .find(|model| Some(&model.id) == chosen.as_ref())
        {
            model.installed = ready.model;
        }
        if self.notice.is_none() || self.notice == old {
            self.notice = self.ready_notice();
        }
    }

    pub fn attach(&mut self, path: PathBuf) -> Result<(), &'static str> {
        if self.attached.len() >= MAX_ATTACHED {
            return Err("At most 3 pictures.");
        }
        self.attached.push(path);
        Ok(())
    }

    pub fn remove_attached(&mut self, index: usize) {
        if index < self.attached.len() {
            self.attached.remove(index);
        }
    }

    #[must_use]
    pub fn can_send(&self) -> bool {
        self.send_blocked().is_none()
    }

    /// Why Send is disabled, in plain words; None when it can send.
    #[must_use]
    pub fn send_blocked(&self) -> Option<&'static str> {
        if !self.enabled {
            return Some("Pictures are not set up yet.");
        }
        match self.status.state {
            ImageStatusState::Working => Some("A picture is being made."),
            ImageStatusState::Releasing => Some("Freeing the graphics card; one moment."),
            ImageStatusState::Loading => Some("The picture model is loading."),
            ImageStatusState::Idle if self.switching_model => Some("Wait for the model choice."),
            ImageStatusState::Idle if self.input.trim().is_empty() => {
                Some("Describe the picture first.")
            }
            ImageStatusState::Idle => None,
        }
    }

    /// The open chat has a picture that a follow-up would build on.
    #[must_use]
    pub fn remembers(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|c| c.latest_result().is_some())
    }

    /// The model is in the graphics card, here or in another SlimLLM program.
    #[must_use]
    pub fn loaded(&self) -> bool {
        self.status.loaded || self.elsewhere
    }

    /// Why Load is disabled; None when it can load. The window adds its own reasons.
    #[must_use]
    pub fn load_blocked(&self) -> Option<&'static str> {
        if !self.enabled {
            return Some("Pictures are not set up yet.");
        }
        match self.status.state {
            ImageStatusState::Working => Some("A picture is being made."),
            ImageStatusState::Releasing => Some("Freeing the graphics card; one moment."),
            ImageStatusState::Loading => Some("The picture model is loading."),
            ImageStatusState::Idle if self.switching_model => Some("Wait for the model choice."),
            ImageStatusState::Idle if self.loaded() => Some("The model is already loaded."),
            ImageStatusState::Idle if !self.missing().is_empty() => {
                Some("Install what is missing first.")
            }
            ImageStatusState::Idle => None,
        }
    }

    /// Why Unload is disabled; None when this window holds the graphics card.
    #[must_use]
    pub fn unload_blocked(&self) -> Option<&'static str> {
        match self.status.state {
            ImageStatusState::Working => Some("A picture is being made. Stop it first."),
            ImageStatusState::Releasing => Some("Freeing the graphics card; one moment."),
            ImageStatusState::Loading => None,
            ImageStatusState::Idle if self.status.holds_gpu => None,
            ImageStatusState::Idle if self.elsewhere => {
                Some("Another SlimLLM program loaded the model; unload it there.")
            }
            ImageStatusState::Idle => Some("The model is not loaded."),
        }
    }

    pub fn take_request(&mut self) -> Option<SendRequest> {
        self.can_send().then(|| self.compose())
    }

    /// Takes the message out of the box.
    pub(crate) fn compose(&mut self) -> SendRequest {
        let attach = std::mem::take(&mut self.attached);
        let fresh = std::mem::take(&mut self.start_fresh) && self.remembers();
        self.last_fresh = fresh;
        let picked = self.take_picked().filter(|_| !fresh);
        self.last_picked.clone_from(&picked);
        let base = if picked.is_some() {
            picked
        } else if attach.is_empty() && !fresh {
            self.current.as_ref().and_then(|conversation| {
                conversation
                    .turns
                    .iter()
                    .rev()
                    .find(|turn| turn.status == TurnStatus::Done)
                    .map(|turn| turn.id.clone())
            })
        } else {
            None
        };

        SendRequest {
            conversation: self
                .current
                .as_ref()
                .map(|conversation| conversation.id.clone()),
            prompt: std::mem::take(&mut self.input).trim().to_owned(),
            attach,
            base,
            size: self.size,
            fresh,
        }
    }

    pub fn apply_status(&mut self, status: Status) {
        // A new picture or a new warning: the old "all copied" no longer counts.
        if status.last != self.status.last || status.output_warning != self.status.output_warning {
            self.warning_hidden = false;
        }
        self.status = status;
    }

    /// The "could not copy" note under the prompt box.
    #[must_use]
    pub fn output_warning(&self) -> Option<&str> {
        self.status
            .output_warning
            .as_deref()
            .filter(|_| !self.warning_hidden)
    }

    pub fn new_conversation(&mut self) {
        self.current = None;
        self.clear_draft();
    }

    pub fn open(&mut self, conversation: Conversation) {
        self.current = Some(conversation);
        self.clear_draft();
    }

    /// Undo removed `turn`: shows what is left. An empty prompt box gets the turn's words
    /// and attached pictures back.
    pub fn undone(&mut self, conversation: Conversation, turn: &Turn, attached: Vec<PathBuf>) {
        self.current = Some(conversation);
        self.error = None;
        if matches!(turn.kind, TurnKind::Improve | TurnKind::Upscale)
            || !self.input.trim().is_empty()
            || !self.attached.is_empty()
        {
            return;
        }
        self.input.clone_from(&turn.prompt);
        self.attached = attached;
        self.start_fresh = turn.inputs.is_empty() && self.remembers();
    }

    pub fn set_list(&mut self, conversations: Vec<ConversationRow>) {
        self.conversations = conversations;
    }

    fn clear_draft(&mut self) {
        self.input.clear();
        self.attached.clear();
        self.start_fresh = false;
        self.last_fresh = false;
        self.picked = None;
        self.last_picked = None;
        self.error = None;
        self.notice = None;
    }
}

#[path = "image_actions.rs"]
mod actions;
pub use actions::ImageAction;
