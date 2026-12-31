//! A generated picture at full size in the middle of the window, over a dimmed backdrop.
//! The wheel zooms at the pointer, dragging moves a zoomed picture and a click puts it back
//! to fitted, a double-click zooms in. A click on the fitted picture or beside it (or Esc) puts
//! it away; a drag does not. Right-clicking it, or any small picture that opens it, offers to
//! copy the full-size picture.

use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{self, Button, Response, Sense, TextureHandle, Vec2, vec2};

use crate::image_cards::{button, card_button_id};

/// Room kept around a picture that is too big for the window.
const EDGE: f32 = 32.0;
/// Longest side of the preview's texture; no window shows more.
const LARGEST: usize = 4096;
/// Closest zoom: this many screen points to one picture pixel.
const CLOSEST: f32 = 8.0;

/// How the big picture is looked at.
#[derive(Clone, Copy)]
struct View {
    /// Times the fitted size.
    zoom: f32,
    /// The part of the picture in the middle, each way from 0 to 1.
    centre: Vec2,
    /// When a click last put the picture back to fitted, so the second click of a quick pair
    /// does not zoom straight in again.
    unzoomed_at: f64,
    /// The fitted picture was clicked: it goes away then, unless a second click makes it a
    /// double-click.
    leaves_at: Option<f64>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            centre: vec2(0.5, 0.5),
            unzoomed_at: f64::NEG_INFINITY,
            leaves_at: None,
        }
    }
}

fn view_key() -> egui::Id {
    egui::Id::unique("image-preview-view")
}

/// True while the big picture is up; the wheel then zooms it.
pub(crate) fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<(TextureHandle, PathBuf)>(key()).is_some())
}

/// Zooms and moves `view` by what the mouse did to the picture. `full` is its size in points
/// when fitted, `most` the closest zoom.
fn steer(ui: &egui::Ui, shown: &Response, view: &mut View, full: Vec2, most: f32) {
    let zoom_to = |view: &mut View, zoom: f32| {
        let zoom = zoom.clamp(1.0, most);
        if let Some(pointer) = shown.hover_pos() {
            // What is under the pointer stays under it.
            let away = pointer - shown.rect.center();
            view.centre += away / (full * view.zoom) - away / (full * zoom);
        }
        view.zoom = zoom;
    };
    if shown.hovered() {
        let factor = ui.input(|i| (i.smooth_scroll_delta().y * 0.0025).exp() * i.zoom_delta());
        if factor != 1.0 {
            zoom_to(view, view.zoom * factor);
        }
        ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
    }
    let now = ui.input(|i| i.time);
    if shown.clicked() && view.zoom > 1.0 {
        zoom_to(view, 1.0);
        view.unzoomed_at = now;
    } else if shown.clicked() && now - view.unzoomed_at > 0.6 {
        if shown.double_clicked() {
            zoom_to(view, 3.0);
        } else {
            let wait = ui.ctx().options(|o| o.input_options.max_double_click_delay);
            view.leaves_at = Some(now + wait);
        }
    }
    if view.zoom > 1.0 || shown.dragged() {
        view.leaves_at = None;
    }
    if shown.dragged_by(egui::PointerButton::Primary) {
        view.centre -= shown.drag_delta() / (full * view.zoom);
    }
}

/// Keeps the middle where no empty space would show; `seen` is the share of the picture shown.
fn keep_inside(centre: Vec2, seen: Vec2) -> Vec2 {
    let half = seen / 2.0;
    vec2(
        centre.x.clamp(half.x, (1.0 - half.x).max(half.x)),
        centre.y.clamp(half.y, (1.0 - half.y).max(half.y)),
    )
}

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
    ctx.data_mut(|d| {
        d.insert_temp(key(), (texture, path.to_path_buf()));
        d.insert_temp(view_key(), View::default());
    });
    ctx.request_repaint();
    true
}

/// Draws the big picture when one is open. It keeps its own size unless the window is smaller.
pub(crate) fn show(ctx: &egui::Context) -> Option<&'static str> {
    let (texture, path) = ctx.data(|d| d.get_temp::<(TextureHandle, PathBuf)>(key()))?;
    let mut failed = None;
    let mut leaves = false;
    let room = (ctx.content_rect().size() - vec2(EDGE, EDGE) * 2.0).max(vec2(1.0, 1.0));
    let modal = crate::view_dialog::modal(ctx, egui::Id::unique("image-preview-modal"))
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let size = texture.size_vec2();
            let full = size * (room.x / size.x).min(room.y / size.y).min(1.0);
            let most = (CLOSEST * size.x / full.x).max(1.0);
            let mut view = ui
                .data(|d| d.get_temp::<View>(view_key()))
                .unwrap_or_default();
            // The frame grows with the zoom until it fills the window.
            let canvas = (full * view.zoom).min(room);
            let (rect, shown) = ui.allocate_exact_size(canvas, Sense::click_and_drag());
            let seen = canvas / (full * view.zoom);
            view.centre = keep_inside(view.centre, seen);
            let uv = egui::Rect::from_center_size(view.centre.to_pos2(), seen);
            egui::Image::new((texture.id(), canvas))
                .uv(uv)
                .paint_at(ui, rect);
            let before = view.zoom;
            steer(ui, &shown, &mut view, full, most);
            view.centre = keep_inside(
                view.centre,
                (full * view.zoom).min(room) / (full * view.zoom),
            );
            if view.zoom != before || shown.dragged() {
                ui.ctx().request_repaint();
            }
            if let Some(at) = view.leaves_at {
                let left = at - ui.input(|i| i.time);
                leaves = left <= 0.0;
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f64(left.max(0.0)));
            }
            ui.data_mut(|d| d.insert_temp(view_key(), view));
            let shown = if view.zoom > 1.0 {
                shown.on_hover_and_drag_cursor(egui::CursorIcon::Grab)
            } else {
                shown
            };
            ui.interact(shown.rect, preview_id(), Sense::hover());
            failed = copy_menu(&shown, &path, "preview").err();
        });
    if modal.should_close() || leaves {
        ctx.data_mut(|d| d.remove::<(TextureHandle, PathBuf)>(key()));
        ctx.request_repaint();
    }
    failed
}
