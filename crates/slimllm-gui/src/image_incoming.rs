//! Pictures that reach Images without the Attach dialog: files dropped on the window and
//! pictures pasted from the clipboard (Ctrl+V, or right-click > Paste).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Sense, ViewportCommand};

use crate::image_state::{ImageAction, ImageState, MAX_ATTACHED};
use crate::state::Action;
use crate::theme;

const FULL: &str = "At most 3 pictures.";
const NOT_A_PICTURE: &str = "Only PNG, JPEG and WebP pictures can be added.";
/// Pasted pictures are kept this long; a sent one has its own copy in the conversation.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// The right-click area behind the conversation.
pub(crate) fn chat_id() -> egui::Id {
    egui::Id::unique("image-chat")
}

/// Asks to add what was dropped on the window or pasted in this frame.
pub(crate) fn collect(ui: &egui::Ui, actions: &mut Vec<Action>) {
    let (dropped, pasted) = ui.input(|input| {
        let dropped: Vec<PathBuf> = input
            .raw
            .dropped_files
            .iter()
            .map(|file| file.path().to_path_buf())
            .collect();
        let pasted: Vec<_> = input
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::PasteImage(picture) => Some(picture.clone()),
                _ => None,
            })
            .collect();
        (dropped, pasted)
    });
    if !dropped.is_empty() {
        actions.push(Action::Image(ImageAction::Dropped(dropped)));
    }
    for picture in pasted {
        actions.push(Action::Image(ImageAction::Pasted(picture)));
    }
}

/// The right-click menu of the conversation. Call before drawing it, so that what is drawn
/// on top (a picture, with its own menu) keeps its clicks.
pub(crate) fn chat_menu(ui: &egui::Ui, input: egui::Id) {
    let area = ui.interact(ui.max_rect(), chat_id(), Sense::click());
    area.context_menu(|ui| {
        let paste = egui::Button::new("Paste").shortcut_text("Ctrl+V");
        if ui.add(paste).clicked() {
            // Pasted text belongs in the prompt box; a pasted picture is attached.
            ui.ctx().memory_mut(|m| m.request_focus(input));
            ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
            ui.close();
        }
    });
}

/// Says what letting go will do while a file is held over the window.
pub(crate) fn drop_hint(ui: &mut egui::Ui) {
    if ui.input(|input| !input.raw.hovered_files.is_empty()) {
        ui.label(theme::muted(ui, "Drop to add the picture."));
    }
}

fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["png", "jpg", "jpeg", "webp"]
            .iter()
            .any(|ok| e.eq_ignore_ascii_case(ok))
    })
}

impl ImageState {
    /// Adds dropped files as Attach would; says why one was left out.
    pub(crate) fn add_dropped(&mut self, paths: Vec<PathBuf>) {
        self.error = None;
        for path in paths {
            if !is_picture(&path) {
                self.error = Some(NOT_A_PICTURE.into());
            } else if let Err(message) = self.attach(path) {
                self.error = Some(message.into());
            }
        }
    }

    /// Where to save a pasted picture; None (with the reason shown) when it cannot be added.
    pub(crate) fn paste_folder(&mut self) -> Option<PathBuf> {
        if self.attached.len() >= MAX_ATTACHED {
            self.error = Some(FULL.into());
            return None;
        }
        self.error = None;
        self.images_dir.as_ref().map(|dir| dir.join("pasted"))
    }
}

/// Writes a pasted picture to a new PNG file in `folder`, dropping old ones there.
pub(crate) fn save_pasted(folder: &Path, picture: &egui::ColorImage) -> Result<PathBuf, String> {
    let failed = |e: &dyn std::fmt::Display| format!("Could not paste the picture: {e}");
    fs::create_dir_all(folder).map_err(|e| failed(&e))?;
    remove_old(folder);
    let pixels: Vec<u8> = picture
        .pixels
        .iter()
        .flat_map(|pixel| pixel.to_srgba_unmultiplied())
        .collect();
    let [width, height] = picture.size.map(|side| u32::try_from(side).unwrap_or(0));
    let buffer = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| failed(&"the clipboard picture is damaged"))?;
    // A new name each time: the thumbnails are remembered by path.
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = folder.join(format!("paste-{time}.png"));
    buffer.save(&path).map_err(|e| failed(&e))?;
    Ok(path)
}

fn remove_old(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > KEPT);
        if old && entry.file_name().to_string_lossy().starts_with("paste-") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
#[path = "image_incoming_tests.rs"]
mod tests;
