//! Images work for the window: every button calls the shared `slimllm_image::Images`; long
//! operations run on the app runtime and report back as `Reply::Image`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;
use slimllm_image::error::ImageError;
use slimllm_image::ops::Images;
use slimllm_image::ops_types::{Copied, Started, Status};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::backend::ReplySender;
use crate::image_state::{Confirm, ConversationRow, Doomed, ImageAction};
use crate::state::{GuiState, Reply};

#[path = "image_backend_dialogs.rs"]
mod dialogs;
#[path = "image_backend_models.rs"]
mod models;
#[path = "image_backend_ops.rs"]
mod ops;

/// The window keeps the picture model loaded, as Chat keeps its model: until Unload, or
/// until Chat needs the graphics card.
const IDLE_RELEASE: Duration = slimllm_image::worker::KEEP_LOADED;
/// How long closing the window waits for the graphics card to be given back.
const CLOSE_WAIT: Duration = Duration::from_secs(20);

pub struct ImageOptions {
    pub paths: AppPaths,
    pub config: Config,
    pub config_path: Option<PathBuf>,
    pub exe: PathBuf,
}

/// What the background tasks tell the window.
#[derive(Debug)]
pub enum ImageReply {
    /// New progress, and/or the lists to show after a turn changed.
    Update {
        status: Option<Box<Status>>,
        list: Option<Vec<ConversationRow>>,
        conversation: Option<slimllm_image::store_types::Conversation>,
    },
    /// Something failed; `restore` is the prompt to put back in the box.
    Failed {
        message: String,
        restore: Option<String>,
    },
    Notice(String),
    /// The Output folder setting changed.
    Output(Option<PathBuf>),
    /// Pictures were copied to the Output folder; `quiet` says nothing when none were due.
    Copied {
        folder: PathBuf,
        done: Copied,
        quiet: bool,
    },
    /// The folder picker closed; `true` when a folder was set and the copies made.
    Picked(bool),
    /// A delete or Clear history ended: the note to show and the conversations left.
    Removed {
        result: Result<String, String>,
        list: Vec<ConversationRow>,
    },
    Attached(PathBuf),
    /// A pasted picture was saved to this file, or why it could not be.
    Pasted(Result<PathBuf, String>),
    /// The graphics card is big enough for Improve.
    ImproveOk,
    /// The next picture of the queue started, or could not (it is given back).
    QueueStarted(Option<Box<(slimllm_image::ops_types::SendRequest, ImageError)>>),
    /// Improve waits for its model to be downloaded.
    NeedsImproveModel(crate::image_improve::Pending),
    /// Whether another SlimLLM program has the model loaded.
    Elsewhere(bool),
    ModelChoice {
        selected: Option<String>,
        models: Vec<crate::image_state::ImageModel>,
        ready: slimllm_image::Ready,
        error: Option<String>,
    },
}

pub struct ImageBackend {
    pub(crate) rt: Handle,
    pub(crate) tx: ReplySender,
    pub(crate) images: Arc<Images>,
    /// Reads the card's total memory; tests replace it, and by default there is no card.
    pub(crate) gpu_total: fn() -> Option<u64>,
    images_dir: PathBuf,
    /// The conversation on screen, shared with the progress task.
    pub(crate) open_id: Arc<Mutex<Option<String>>>,
    watcher: Option<JoinHandle<()>>,
    desktop: ops::Desktop,
}

impl ImageBackend {
    pub fn new(rt: Handle, tx: ReplySender, options: ImageOptions) -> Result<Self, ImageError> {
        let deps = Images::real_deps(
            options.paths.clone(),
            options.config,
            options.config_path,
            IDLE_RELEASE,
            options.exe,
        )?;
        let images = Images::spawn(&rt, deps);
        let mut backend =
            Self::from_images(rt, tx, images, options.paths.data_dir().join("images"));
        backend.gpu_total = slimllm_core::setup::gpu_total_mib;
        Ok(backend)
    }

    /// Wraps an existing `Images` (tests pass one made with fakes).
    pub(crate) fn from_images(
        rt: Handle,
        tx: ReplySender,
        images: Images,
        images_dir: PathBuf,
    ) -> Self {
        let images = Arc::new(images);
        let open_id = Arc::new(Mutex::new(None));
        let watcher = Some(rt.spawn(ops::watch(
            Arc::clone(&images),
            Arc::clone(&open_id),
            tx.clone(),
        )));
        Self {
            rt,
            tx,
            images,
            gpu_total: || None,
            images_dir,
            open_id,
            watcher,
            desktop: ops::Desktop::default(),
        }
    }

    pub fn initialize(&self, state: &mut GuiState) {
        state.image.enabled = true;
        state.image.images_dir = Some(self.images_dir.clone());
        state.image.set_list(self.images.store().list());
        state.image.output = self.images.store().output().folder;
        state.image.apply_status(self.images.status());
        state.image.elsewhere = self.images.loaded_elsewhere();
        state.image.engine_bytes = ops::engine_bytes();
        self.refresh_ready(state);
        self.check_improve_card();
    }

    #[cfg(test)]
    pub(crate) fn images(&self) -> Arc<Images> {
        Arc::clone(&self.images)
    }

    /// Reads again what is installed (after a setup job or a model download).
    pub fn refresh_ready(&self, state: &mut GuiState) {
        models::refresh(&self.images, state);
    }

    pub fn perform(&mut self, state: &mut GuiState, action: ImageAction) {
        match action {
            ImageAction::Send => {
                if let Some(improve) = state.image.take_improve_phrase() {
                    return self.perform(state, improve);
                }
                let Some(request) = state.image.take_request() else {
                    return;
                };
                state.image.error = None;
                let restore = Some(request.prompt.clone());
                let images = Arc::clone(&self.images);
                self.start(restore, async move { images.send(request).await });
            }
            ImageAction::Retry { turn } => {
                let Some(id) = state.image.current.as_ref().map(|c| c.id.clone()) else {
                    return;
                };
                let images = Arc::clone(&self.images);
                self.start(None, async move { images.retry(&id, &turn).await });
            }
            ImageAction::Upscale { turn, factor } => {
                let Some(id) = state.image.current.as_ref().map(|c| c.id.clone()) else {
                    return;
                };
                let images = Arc::clone(&self.images);
                self.start(
                    None,
                    async move { images.upscale(&id, &turn, factor).await },
                );
            }
            ImageAction::Undo { turn } => ops::undo(self, state, &turn),
            ImageAction::Improve { turn } => {
                if let Some(id) = state.image.current.as_ref().map(|c| c.id.clone()) {
                    self.improve(state, id, turn, true);
                }
            }
            ImageAction::Enqueue => state.image.enqueue(),
            ImageAction::Queue { prompt } => {
                let request = crate::image_queue::new_picture(&prompt);
                state.image.queue.push(request);
            }
            ImageAction::Unqueue(index) => state.image.unqueue(index),
            ImageAction::QueueGo => self.start_queued(state),
            ImageAction::Stop => self.images.stop(),
            ImageAction::Fork { turn } => self.fork(state, &turn),
            ImageAction::Load => {
                state.image.error = None;
                let images = Arc::clone(&self.images);
                self.hold(async move { images.load().await });
            }
            ImageAction::Unload => {
                state.image.queue.pause();
                let images = Arc::clone(&self.images);
                self.hold(async move { images.release().await });
            }
            ImageAction::New => {
                self.set_open(None);
                state.image.new_conversation();
            }
            ImageAction::Open { id } => match self.images.open(&id) {
                Ok(conversation) => {
                    self.set_open(Some(id));
                    state.image.open(conversation);
                }
                Err(error) => state.image.error = Some(error.to_string()),
            },
            ImageAction::Rename { id, title } => {
                match self.images.store().rename(&id, &title) {
                    Ok(()) => {
                        if state.image.current.as_ref().is_some_and(|c| c.id == id)
                            && let Ok(conversation) = self.images.open(&id)
                        {
                            state.image.current = Some(conversation);
                        }
                    }
                    Err(error) => state.image.error = Some(error.to_string()),
                }
                self.refresh(state);
            }
            ImageAction::AskDelete { id } => {
                let row = state.image.conversations.iter().find(|c| c.id == id);
                if let Some(title) = row.map(|c| c.title.clone()) {
                    self.ask(state, Doomed::One { id, title });
                }
            }
            ImageAction::AskClearAll => self.ask(state, Doomed::All),
            ImageAction::Delete { id } => {
                state.image.error = None;
                ops::remove(&self.rt, &self.tx, &self.images, &self.open_id, Some(id));
            }
            ImageAction::ClearAll => {
                state.image.error = None;
                ops::remove(&self.rt, &self.tx, &self.images, &self.open_id, None);
            }
            ImageAction::Refresh => self.refresh_ready(state),
            ImageAction::AddModel => self.choose_model(state, None),
            ImageAction::SelectModel(id) => self.choose_model(state, Some(id)),
            ImageAction::Attach => {
                dialogs::attach(&self.rt, &self.tx, state.image.attach_dir.clone())
            }
            ImageAction::Dropped(paths) => state.image.add_dropped(paths),
            ImageAction::Pasted(picture) => {
                if let Some(folder) = state.image.paste_folder() {
                    dialogs::save_paste(&self.rt, &self.tx, folder, picture);
                }
            }
            ImageAction::OpenFolder => {
                state.image.error = None;
                let desktop = Some(&self.desktop);
                ops::copy_and_open(&self.rt, &self.tx, &self.images, desktop, true);
            }
            ImageAction::PickOutput => {
                state.image.error = None;
                ops::pick_output(&self.rt, &self.tx, &self.images, &self.desktop);
            }
            ImageAction::CopyMissing => {
                state.image.error = None;
                ops::copy_and_open(&self.rt, &self.tx, &self.images, None, false);
            }
            ImageAction::RetryCopies => {
                state.image.output = self.images.store().output().folder;
                ops::copy_and_open(&self.rt, &self.tx, &self.images, None, true);
            }
            ImageAction::Save { turn } => {
                match state.image.current.as_ref().map(|c| c.id.clone()) {
                    Some(id) => dialogs::export_dialog(&self.rt, &self.tx, &self.images, id, turn),
                    None => state.image.error = Some("Open a conversation first.".into()),
                }
            }
        }
    }

    /// Stops the picture being made and gives the graphics card back (app close).
    pub fn shutdown(&mut self) {
        if let Some(watcher) = self.watcher.take() {
            watcher.abort();
        }
        self.images.stop();
        let images = Arc::clone(&self.images);
        let _ = self
            .rt
            .block_on(async move { tokio::time::timeout(CLOSE_WAIT, images.release()).await });
    }

    /// Puts up the window that asks before deleting.
    fn ask(&self, state: &mut GuiState, what: Doomed) {
        state.image.output = self.images.store().output().folder;
        state.image.confirm = Some(Confirm {
            what,
            needs_folder: state.image.output.is_none(),
        });
    }

    fn refresh(&self, state: &mut GuiState) {
        state.image.set_list(self.images.store().list());
    }

    /// A new chat with the picture of `turn` attached, waiting for words.
    fn fork(&self, state: &mut GuiState, turn: &str) {
        let image = &state.image;
        let chat = image.current.as_ref();
        let turn = chat.and_then(|c| c.turns.iter().find(|t| t.id == turn));
        let Some(picture) = turn.and_then(|t| crate::image_cards::picture_path(image, t)) else {
            return;
        };
        self.set_open(None);
        state.image.new_conversation();
        state.image.attached.push(picture);
    }

    fn set_open(&self, id: Option<String>) {
        if let Ok(mut open) = self.open_id.lock() {
            *open = id;
        }
    }

    /// Runs `load`/`release` away from the window; progress arrives through the watcher.
    fn hold(&self, job: impl Future<Output = Result<(), ImageError>> + Send + 'static) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            match job.await {
                // Cancelled: Unload was pressed while loading.
                Ok(()) | Err(ImageError::Cancelled) => {}
                Err(error) => {
                    let reply = ImageReply::Failed {
                        message: error.to_string(),
                        restore: None,
                    };
                    tx.send(0, Reply::Image(reply));
                }
            }
        });
    }

    /// Runs `send`/`retry` away from the window; on success the new turn is shown.
    fn start(
        &self,
        restore: Option<String>,
        job: impl Future<Output = Result<Started, ImageError>> + Send + 'static,
    ) {
        let (images, open, tx) = (
            Arc::clone(&self.images),
            Arc::clone(&self.open_id),
            self.tx.clone(),
        );
        self.rt.spawn(async move {
            let reply = match job.await {
                Ok(started) => show_started(&images, &open, started),
                Err(error) => ImageReply::Failed {
                    message: error.to_string(),
                    restore,
                },
            };
            tx.send(0, Reply::Image(reply));
        });
    }
}

/// The saved list and the conversation on screen, as they are now.
pub(crate) fn shown(images: &Images, open: &Mutex<Option<String>>) -> ImageReply {
    ops::reload(images, open, None)
}

/// A new turn is being made: its conversation is the one on screen.
pub(crate) fn show_started(
    images: &Images,
    open: &Mutex<Option<String>>,
    started: Started,
) -> ImageReply {
    if let Ok(mut id) = open.lock() {
        *id = Some(started.conversation);
    }
    ops::reload(images, open, None)
}

#[cfg(test)]
#[path = "image_backend_tests.rs"]
pub(crate) mod tests;
