//! The Attach and Save dialogs of Images, run off the window's thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use slimllm_image::ops::Images;
use tokio::runtime::Handle;

use super::{ImageReply, ops::export_to};
use crate::backend::ReplySender;
use crate::state::Reply;

const PICTURE_TYPES: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// Asks for a picture to use as a reference, off the window's thread.
pub(super) fn attach(rt: &Handle, tx: &ReplySender, last: Option<PathBuf>) {
    let tx = tx.clone();
    rt.spawn_blocking(move || {
        let start = last.filter(|dir| dir.is_dir()).unwrap_or_else(|| {
            directories::UserDirs::new()
                .and_then(|dirs| dirs.picture_dir().map(Path::to_path_buf))
                .unwrap_or_default()
        });
        if let Some(path) = crate::folder_dialog::pick_open_file(&start, &PICTURE_TYPES) {
            tx.send(0, Reply::Image(ImageReply::Attached(path)));
        }
    });
}

/// Saves a pasted picture as a file, off the window's thread.
pub(super) fn save_paste(
    rt: &Handle,
    tx: &ReplySender,
    folder: PathBuf,
    picture: Arc<eframe::egui::ColorImage>,
) {
    let tx = tx.clone();
    rt.spawn_blocking(move || {
        let saved = crate::image_incoming::save_pasted(&folder, &picture);
        tx.send(0, Reply::Image(ImageReply::Pasted(saved)));
    });
}

/// Asks where to save a finished picture, then writes it. The save dialog itself asks before
/// replacing a file, so a chosen file that exists is replaced.
pub(super) fn export_dialog(
    rt: &Handle,
    tx: &ReplySender,
    images: &Arc<Images>,
    id: String,
    turn: String,
) {
    let (tx, images) = (tx.clone(), Arc::clone(images));
    rt.spawn_blocking(move || {
        let start = directories::UserDirs::new()
            .and_then(|dirs| dirs.picture_dir().map(Path::to_path_buf))
            .unwrap_or_default();
        let Some(path) =
            crate::folder_dialog::pick_save_file(&start, "picture.png", &["png", "jpg", "webp"])
        else {
            return;
        };
        let overwrite = path.exists();
        let reply = match export_to(&images, &id, &turn, &path, overwrite) {
            Ok(text) => ImageReply::Notice(text),
            Err(message) => ImageReply::Failed {
                message,
                restore: None,
            },
        };
        tx.send(0, Reply::Image(reply));
    });
}
