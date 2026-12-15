//! A generated picture at full size in the middle of the window, over a dimmed backdrop.
//! Clicking away from it (or pressing Esc) puts it away. Right-clicking it, or any small
//! picture that opens it, offers to copy the full-size picture.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Button, Response, Sense, TextureHandle, vec2};

use crate::image_cards::{button, card_button_id};

/// Room kept around a picture that is too big for the window.
const EDGE: f32 = 32.0;
/// Longest side of the preview's texture; no window shows more.
const LARGEST: usize = 4096;

/// Id of the big picture, so tests can find it.
pub(crate) fn preview_id() -> egui::Id {
    egui::Id::unique("image-preview")
}

fn key() -> egui::Id {
    egui::Id::unique("image-preview-texture")
}

const NOT_OPENED: &str = "The picture could not be opened.";
const NOT_COPIED: &str = "The picture could not be copied.";

/// Puts the full-size picture at `path` on the clipboard.
pub(crate) fn copy(ctx: &egui::Context, path: &Path) -> Result<(), &'static str> {
    let picture = image::open(path).map_err(|_| NOT_COPIED)?.to_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied(
        size,
        picture.as_raw(),
    ));
    Ok(())
}

/// The right-click menu of a picture; `name` tells it apart from the others.
fn copy_menu(shown: &Response, path: &Path, name: &str) -> Result<(), &'static str> {
    let mut result = Ok(());
    shown.context_menu(|ui| {
        let id = card_button_id("Copy picture", name);
        if button(ui, Button::new("Copy"), id, true).clicked() {
            result = copy(ui.ctx(), path);
        }
    });
    result
}

/// Makes a shown picture open large on a click and copy from its right-click menu. `shown`
/// must sense clicks. The message says what went wrong, if anything did.
pub(crate) fn clickable(shown: Response, path: &Path, name: &str) -> Option<&'static str> {
    let shown = shown.on_hover_cursor(egui::CursorIcon::PointingHand);
    if shown.clicked() && !open(&shown.ctx, path) {
        return Some(NOT_OPENED);
    }
    copy_menu(&shown, path, name).err()
}

/// Shows the picture at `path` large from the next frame on. False when it cannot be read.
pub(crate) fn open(ctx: &egui::Context, path: &Path) -> bool {
    let Ok(picture) = image::open(path) else {
        return false;
    };
    let side = ctx.input(|i| i.max_texture_side).min(LARGEST);
    let side = u32::try_from(side).unwrap_or(u32::MAX);
    let picture = if picture.width().max(picture.height()) > side {
        picture.thumbnail(side, side)
    } else {
        picture
    };
    let picture = picture.to_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw());
    let texture = ctx.load_texture("image-preview", color, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key(), (texture, path.to_path_buf())));
    ctx.request_repaint();
    true
}

/// Draws the big picture when one is open. It keeps its own size unless the window is smaller.
pub(crate) fn show(ctx: &egui::Context) -> Option<&'static str> {
    let (texture, path) = ctx.data(|d| d.get_temp::<(TextureHandle, PathBuf)>(key()))?;
    let mut failed = None;
    let room = (ctx.content_rect().size() - vec2(EDGE, EDGE) * 2.0).max(vec2(1.0, 1.0));
    let modal = crate::view_dialog::modal(ctx, egui::Id::unique("image-preview-modal"))
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let size = texture.size_vec2();
            let scale = (room.x / size.x).min(room.y / size.y).min(1.0);
            let picture = egui::Image::new((texture.id(), size * scale));
            let shown = ui.add(picture.sense(Sense::click()));
            ui.interact(shown.rect, preview_id(), Sense::hover());
            failed = copy_menu(&shown, &path, "preview").err();
        });
    if modal.should_close() {
        ctx.data_mut(|d| d.remove::<(TextureHandle, PathBuf)>(key()));
        ctx.request_repaint();
    }
    failed
}
