//! Progress watching, reloads and the window's handling of Images replies.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use slimllm_image::ops::Images;
use slimllm_image::ops_types::Copied;
use tokio::runtime::Handle;

use slimllm_image::error::ImageError;
use slimllm_image::store_types::Input;

use super::{ImageBackend, ImageReply};
use crate::backend::ReplySender;
use crate::image_state::Confirm;
use crate::state::{GuiState, Reply};

type Pick = dyn Fn(&Path) -> Option<PathBuf> + Send + Sync;
type Show = dyn Fn(&Path) -> Result<(), String> + Send + Sync;

/// The system's folder picker and file manager; tests put fakes here.
#[derive(Clone)]
pub(crate) struct Desktop {
    pub pick: Arc<Pick>,
    pub show: Arc<Show>,
}

impl Default for Desktop {
    fn default() -> Self {
        Self {
            pick: Arc::new(crate::folder_dialog::pick_output_folder),
            show: Arc::new(|folder| {
                slimllm_image::folder::show_folder(folder).map_err(|error| error.to_string())
            }),
        }
    }
}

fn open_folder(desktop: &Desktop, tx: &ReplySender, folder: &Path) {
    if let Err(error) = (desktop.show)(folder) {
        let reply = ImageReply::Failed {
            message: format!("Could not open the folder: {error}"),
            restore: None,
        };
        tx.send(0, Reply::Image(reply));
    }
}

/// Copies what has no copy in an Output folder yet and tells the window. `quiet` keeps the
/// note away when there was nothing to copy.
fn copy_missing(images: &Images, tx: &ReplySender, folder: PathBuf, quiet: bool) {
    let done = images.store().copy_missing();
    let reply = ImageReply::Copied {
        folder,
        done,
        quiet,
    };
    tx.send(0, Reply::Image(reply));
}

/// The person picks the Output folder; then the pictures are copied there and it opens.
pub(super) fn pick_output(rt: &Handle, tx: &ReplySender, images: &Arc<Images>, desktop: &Desktop) {
    let (tx, images, desktop) = (tx.clone(), Arc::clone(images), desktop.clone());
    rt.spawn_blocking(move || {
        let start = images
            .store()
            .output()
            .folder
            .or_else(|| {
                directories::UserDirs::new()
                    .and_then(|dirs| dirs.picture_dir().map(Path::to_path_buf))
            })
            .unwrap_or_default();
        let Some(folder) = (desktop.pick)(&start) else {
            tx.send(0, Reply::Image(ImageReply::Picked(false)));
            return;
        };
        if let Err(error) = images.store().set_output(&folder) {
            let reply = ImageReply::Failed {
                message: error.to_string(),
                restore: None,
            };
            tx.send(0, Reply::Image(reply));
            tx.send(0, Reply::Image(ImageReply::Picked(false)));
            return;
        }
        copy_missing(&images, &tx, folder.clone(), false);
        tx.send(0, Reply::Image(ImageReply::Picked(true)));
        open_folder(&desktop, &tx, &folder);
    });
}

/// Opens the Output folder (when `open`) and copies what is missing there.
pub(super) fn copy_and_open(
    rt: &Handle,
    tx: &ReplySender,
    images: &Arc<Images>,
    desktop: Option<&Desktop>,
    quiet: bool,
) {
    let Some(folder) = images.store().output().folder else {
        if !quiet {
            let message = ImageError::NoOutput.to_string();
            let reply = ImageReply::Failed {
                message,
                restore: None,
            };
            tx.send(0, Reply::Image(reply));
        }
        return;
    };
    let (tx, images, desktop) = (tx.clone(), Arc::clone(images), desktop.cloned());
    rt.spawn_blocking(move || {
        if let Some(desktop) = desktop {
            open_folder(&desktop, &tx, &folder);
        }
        copy_missing(&images, &tx, folder, quiet);
    });
}

/// Deletes a picture and its message and puts the words back in the prompt box.
pub(super) fn undo(backend: &ImageBackend, state: &mut GuiState, turn: &str) {
    let Some(id) = state.image.current.as_ref().map(|c| c.id.clone()) else {
        return;
    };
    let images = &backend.images;
    let result = images.undo(&id, turn).and_then(|removed| {
        let attached = removed.inputs.iter().filter_map(|input| match input {
            Input::Attached { file, .. } => images.store().picture_path(&id, file).ok(),
            Input::Turn { .. } => None,
        });
        let attached = attached.collect();
        Ok((images.open(&id)?, removed, attached))
    });
    match result {
        Ok((conversation, removed, attached)) => {
            state.image.undone(conversation, &removed, attached);
        }
        Err(error) => state.image.error = Some(error.to_string()),
    }
    backend.refresh(state);
}

/// Deletes one conversation (`id`) or all of them, keeping any whose pictures are not safe
/// in the Output folder. Copies, so it runs off the window's thread.
pub(super) fn remove(
    rt: &Handle,
    tx: &ReplySender,
    images: &Arc<Images>,
    open: &Arc<Mutex<Option<String>>>,
    id: Option<String>,
) {
    let (tx, images, open) = (tx.clone(), Arc::clone(images), Arc::clone(open));
    rt.spawn_blocking(move || {
        let result = match id {
            Some(id) => images.delete_kept(&id).map(|()| String::new()),
            None => images.clear_all().map(|cleared| cleared.message()),
        }
        .map_err(|error| error.to_string());
        let list = images.store().list();
        if let Ok(mut open) = open.lock()
            && open
                .as_ref()
                .is_some_and(|id| list.iter().all(|row| &row.id != id))
        {
            *open = None;
        }
        tx.send(0, Reply::Image(ImageReply::Removed { result, list }));
    });
}

/// What the note says after copying.
fn copied_note(folder: &Path, done: &Copied) -> String {
    let pictures = if done.copied == 1 {
        "picture"
    } else {
        "pictures"
    };
    let mut note = format!("Copied {} {pictures} to {}.", done.copied, folder.display());
    if done.failed > 0 {
        let why = done.first_error.as_deref().unwrap_or("unknown reason");
        note.push_str(&format!(" Could not copy {}: {why}", done.failed));
    }
    note
}

/// Bytes of the pinned image engine download for this computer.
pub(super) fn engine_bytes() -> u64 {
    use slimllm_core::setup;
    setup::parts()
        .image_engine_assets(&setup::this_platform())
        .iter()
        .map(|asset| asset.bytes)
        .sum()
}

/// How often to look whether another program loaded or unloaded the model.
const ELSEWHERE_CHECK: std::time::Duration = std::time::Duration::from_secs(2);

/// Sends every status change to the window; when a turn ends, also the lists to show.
pub(super) async fn watch(images: Arc<Images>, open: Arc<Mutex<Option<String>>>, tx: ReplySender) {
    let mut rx = images.subscribe();
    let mut seen = rx.borrow().last.clone();
    let mut elsewhere = images.loaded_elsewhere();
    let mut output = images.store().output();
    let mut check = tokio::time::interval(ELSEWHERE_CHECK);
    loop {
        tokio::select! {
            changed = rx.changed() => if changed.is_err() { break },
            _ = check.tick() => {
                // Another program (MCP, the CLI) may set the Output folder.
                let folder = images.store().output();
                if folder != output {
                    output = folder;
                    let reply = ImageReply::Output(output.folder.clone());
                    if !tx.send(0, Reply::Image(reply)) {
                        break;
                    }
                }
                let now = images.loaded_elsewhere();
                if now != elsewhere {
                    elsewhere = now;
                    if !tx.send(0, Reply::Image(ImageReply::Elsewhere(now))) {
                        break;
                    }
                }
                continue;
            }
        }
        let status = rx.borrow_and_update().clone();
        let finished = status.last != seen;
        seen.clone_from(&status.last);
        let reply = if finished {
            reload(&images, &open, Some(Box::new(status)))
        } else {
            ImageReply::Update {
                status: Some(Box::new(status)),
                list: None,
                conversation: None,
            }
        };
        if !tx.send(0, Reply::Image(reply)) {
            break;
        }
    }
}

/// The saved list and the conversation on screen, read fresh from disk.
pub(super) fn reload(
    images: &Images,
    open: &Mutex<Option<String>>,
    status: Option<Box<slimllm_image::ops_types::Status>>,
) -> ImageReply {
    let id = open.lock().ok().and_then(|id| id.clone());
    ImageReply::Update {
        status,
        list: Some(images.store().list()),
        conversation: id.and_then(|id| images.open(&id).ok()),
    }
}

/// Writes the picture of `turn` to `path`; plain-words result either way.
pub(crate) fn export_to(
    images: &Images,
    id: &str,
    turn: &str,
    path: &Path,
    overwrite: bool,
) -> Result<String, String> {
    images
        .store()
        .export(id, Some(turn), path, overwrite)
        .map(|_| format!("Saved to {}.", path.display()))
        .map_err(|error| error.to_string())
}

impl GuiState {
    pub fn on_image_reply(&mut self, reply: ImageReply) {
        match reply {
            ImageReply::Update {
                status,
                list,
                conversation,
            } => {
                if let Some(status) = status {
                    self.image.apply_status(*status);
                }
                if let Some(list) = list {
                    self.image.set_list(list);
                }
                if let Some(conversation) = conversation {
                    self.image.current = Some(conversation);
                }
            }
            ImageReply::Failed { message, restore } => {
                self.image.error = Some(crate::image_state::point_to_bar(message));
                if let Some(prompt) = restore
                    && self.image.input.is_empty()
                {
                    self.image.input = prompt;
                    self.image.start_fresh = self.image.last_fresh;
                }
            }
            ImageReply::Notice(text) => self.image.notice = Some(text),
            ImageReply::Output(folder) => self.image.output = folder,
            ImageReply::Copied {
                folder,
                done,
                quiet,
            } => {
                if done.failed == 0 {
                    self.image.warning_hidden = true;
                }
                if !quiet || done.copied > 0 || done.failed > 0 {
                    self.image.notice = Some(copied_note(&folder, &done));
                }
                self.image.output = Some(folder);
            }
            ImageReply::Picked(set) => {
                if let Some(what) = self.image.after_pick.take()
                    && set
                {
                    self.image.confirm = Some(Confirm {
                        what,
                        needs_folder: false,
                    });
                }
            }
            ImageReply::Removed { result, list } => {
                let gone = self
                    .image
                    .current
                    .as_ref()
                    .is_some_and(|c| list.iter().all(|row| row.id != c.id));
                if gone {
                    self.image.new_conversation();
                }
                self.image.set_list(list);
                match result {
                    Ok(note) if note.is_empty() => {}
                    Ok(note) => self.image.notice = Some(note),
                    Err(message) => self.image.error = Some(message),
                }
            }
            // The backend takes this one: it has a message to send.
            ImageReply::NeedsImproveModel(_) => {}
            ImageReply::ModelChoice {
                selected,
                models,
                ready,
                error,
            } => {
                self.image.switching_model = false;
                self.image.chosen_model = selected;
                self.image.models = models;
                self.image.set_ready(ready);
                self.image.error = error;
            }
            ImageReply::ImproveOk => self.image.improve_ok = true,
            ImageReply::Elsewhere(loaded) => self.image.elsewhere = loaded,
            ImageReply::Attached(path) => {
                self.image.attach_dir = path.parent().map(Path::to_path_buf);
                if let Err(message) = self.image.attach(path) {
                    self.image.error = Some(message.into());
                }
            }
            ImageReply::Pasted(saved) => {
                let added = saved.and_then(|path| self.image.attach(path).map_err(String::from));
                if let Err(message) = added {
                    self.image.error = Some(message);
                }
            }
        }
    }
}
