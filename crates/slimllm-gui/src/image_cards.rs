//! Images view pieces: prompt bubbles, one card per turn, picture textures.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Button, Color32, Response, Sense, Stroke, TextureHandle, vec2};
use slimllm_image::Phase;
use slimllm_image::ops_types::{State as ImageStatusState, Status};
use slimllm_image::store::Store;
use slimllm_image::store_types::{Input, Turn, TurnKind, TurnStatus};

use crate::image_state::{ImageAction, ImageState};
use crate::state::Action;
use crate::theme;

/// Longest side of a finished picture in the view.
pub(crate) const SHOW: u32 = 768;
/// Side of an attached picture's thumbnail in the prompt box.
pub(crate) const THUMB: f32 = 44.0;

/// Id of a card button (`label` is its text), so tests can find it.
pub(crate) fn card_button_id(label: &str, turn: &str) -> egui::Id {
    egui::Id::unique(("image-card", label, turn))
}

/// A button whose response is also findable under `id`; disabled when `enabled` is false.
pub(crate) fn button(
    ui: &mut egui::Ui,
    widget: Button<'_>,
    id: egui::Id,
    enabled: bool,
) -> Response {
    let add = |ui: &mut egui::Ui| {
        let response = ui.add(widget);
        ui.interact(response.rect, id, Sense::hover());
        response
    };
    // No child ui for an enabled button, so that a wrapped row can move it to the next line.
    if enabled {
        add(ui)
    } else {
        ui.add_enabled_ui(false, add).inner
    }
}

/// Side of a sent picture's thumbnail, next to its prompt.
const SENT: f32 = 64.0;

/// Id of the `index`th thumbnail next to a turn's prompt.
pub(crate) fn sent_picture_id(turn: &str, index: usize) -> egui::Id {
    egui::Id::unique(("image-sent", turn, index))
}

/// The words the user sent, with the pictures they added beside them.
pub(crate) fn sent_message(ui: &mut egui::Ui, state: &mut ImageState, turn: &Turn) {
    let pictures = sent_pictures(state, turn);
    ui.horizontal_top(|ui| {
        for (index, path) in pictures.iter().enumerate() {
            let rect = match texture(ui.ctx(), path) {
                Some(texture) => {
                    let picture = egui::Image::from_texture(&texture).max_size(vec2(SENT, SENT));
                    let shown = ui.add(picture.sense(Sense::click()));
                    let rect = shown.rect;
                    let name = format!("{}-sent-{index}", turn.id);
                    if let Some(failed) = crate::image_preview::clickable(shown, path, &name) {
                        state.error = Some(failed.to_owned());
                    }
                    rect
                }
                None => {
                    let (rect, _) = ui.allocate_exact_size(vec2(SENT, SENT), Sense::hover());
                    let color = theme::colors(ui).border;
                    ui.painter().rect_filled(rect, theme::RADIUS_CONTROL, color);
                    rect
                }
            };
            ui.interact(rect, sent_picture_id(&turn.id, index), Sense::hover());
        }
        ui.vertical(|ui| prompt_bubble(ui, &turn.id, &turn.prompt));
    });
}

/// Where the pictures the user added to this turn are on disk.
fn sent_pictures(state: &ImageState, turn: &Turn) -> Vec<PathBuf> {
    let (Some(dir), Some(conversation)) = (state.images_dir.clone(), state.current.as_ref()) else {
        return Vec::new();
    };
    let store = Store::new(dir);
    turn.inputs
        .iter()
        .filter_map(|input| match input {
            Input::Attached { file, .. } => store.picture_path(&conversation.id, file).ok(),
            Input::Turn { .. } => None,
        })
        .collect()
}

fn prompt_bubble(ui: &mut egui::Ui, turn: &str, text: &str) {
    let p = theme::colors(ui);
    egui::Frame::new()
        .fill(p.accent)
        .corner_radius(theme::RADIUS_BUBBLE)
        .inner_margin(egui::Margin::symmetric(theme::SP4 as i8, theme::SP3 as i8))
        .show(ui, |ui| {
            let text = egui::RichText::new(text).color(p.accent_text);
            ui.add(egui::Label::new(text).wrap());
        });
    ui.add_space(theme::SP1);
    let id = card_button_id("Copy prompt", turn);
    if button(ui, Button::new("Copy"), id, true).clicked() {
        ui.ctx().copy_text(text.to_owned());
    }
    ui.add_space(theme::SP2);
}

/// The card under a turn's prompt: progress, the picture with its buttons, or what went wrong.
pub(crate) fn turn_card(
    ui: &mut egui::Ui,
    state: &mut ImageState,
    turn: &Turn,
    actions: &mut Vec<Action>,
) {
    theme::card_frame(ui).show(ui, |ui| match turn.status {
        TurnStatus::Running => running(ui, &state.status, turn, actions),
        TurnStatus::Done => done(ui, state, turn, actions),
        TurnStatus::Failed | TurnStatus::Stopped => ended(ui, turn, actions),
    });
    ui.add_space(theme::SP3);
}

fn running(ui: &mut egui::Ui, status: &Status, turn: &Turn, actions: &mut Vec<Action>) {
    let mine = status.current.as_ref().is_some_and(|c| c.turn == turn.id);
    let progress = status.progress.filter(|_| mine);
    ui.vertical(|ui| {
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Spinner::new().color(theme::colors(ui).accent));
            ui.label(match turn.kind {
                TurnKind::Upscale => crate::image_upscale::WORKING,
                _ => WORKING,
            });
        });
        ui.add_space(theme::SP1);
        let text = progress.map_or("Waiting to start…".to_owned(), |p| {
            crate::image_upscale::phase_text(turn.kind, p.phase)
        });
        ui.label(theme::muted(ui, text));
        ui.add_space(theme::SP1);
        let share = progress.map_or(0.0, |p| f32::from(p.percent.min(100)) / 100.0);
        ui.add(egui::ProgressBar::new(share).desired_width(ui.available_width().min(200.0)));
        ui.add_space(theme::SP1);
        let stop = theme::danger_button(ui, "Stop");
        if button(ui, stop, card_button_id("Stop", &turn.id), true).clicked() {
            actions.push(Action::Image(ImageAction::Stop));
        }
    });
}

/// The sign that a picture is on its way.
pub(crate) const WORKING: &str = "Making your picture...";

/// The engine's phase in plain words.
pub(crate) fn phase_text(phase: Phase) -> String {
    match phase {
        Phase::Starting => "Getting ready…".to_owned(),
        Phase::Reading => "Reading the picture model…".to_owned(),
        Phase::Drawing { step, total } => format!("Step {step} of {total}"),
        Phase::Finishing => "Finishing…".to_owned(),
    }
}

fn done(ui: &mut egui::Ui, state: &mut ImageState, turn: &Turn, actions: &mut Vec<Action>) {
    let path = picture_path(state, turn);
    ui.vertical(|ui| {
        match path.as_deref().and_then(|path| texture(ui.ctx(), path)) {
            Some(texture) => {
                let side = (SHOW as f32).min(ui.available_width()).max(1.0);
                let picture = egui::Image::from_texture(&texture).max_size(vec2(side, side));
                let shown = ui.add(picture.sense(Sense::click()));
                ui.interact(
                    shown.rect,
                    card_button_id("Picture", &turn.id),
                    Sense::hover(),
                );
                if let Some(path) = &path
                    && let Some(failed) = crate::image_preview::clickable(shown, path, &turn.id)
                {
                    state.error = Some(failed.to_owned());
                }
            }
            None => missing(ui),
        }
        ui.vertical(|ui| {
            crate::image_improve::label(ui, turn);
            crate::image_upscale::label(ui, turn);
            ui.add_space(theme::SP1);
            ui.horizontal_wrapped(|ui| {
                // A greyed button sits in its own box, which would squeeze its word onto
                // two lines under a narrow picture.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                let id = |label| card_button_id(label, &turn.id);
                let turn_id = turn.id.clone();
                if button(ui, Button::new("Copy"), id("Copy"), path.is_some()).clicked()
                    && let Some(path) = &path
                {
                    copy_picture(ui.ctx(), state, path);
                }
                if button(ui, Button::new("Save"), id("Save"), true).clicked() {
                    actions.push(Action::Image(ImageAction::Save {
                        turn: turn_id.clone(),
                    }));
                }
                let original = turn.kind != TurnKind::Upscale;
                if original && button(ui, Button::new("Retry"), id("Retry"), true).clicked() {
                    actions.push(Action::Image(ImageAction::Retry {
                        turn: turn_id.clone(),
                    }));
                }
                let idle = state.status.state != ImageStatusState::Working;
                if button(ui, Button::new("Undo"), id("Undo"), idle)
                    .on_hover_text("Delete this picture and put your words back in the box")
                    .clicked()
                {
                    let turn = turn_id.clone();
                    actions.push(Action::Image(ImageAction::Undo { turn }));
                }
                if original {
                    crate::image_improve::improve_button(ui, state, turn, actions);
                    crate::image_upscale::menu(ui, state, turn, actions);
                }
                if button(ui, Button::new("Fork"), id("Fork"), path.is_some())
                    .on_hover_text("Start a new chat with this picture attached")
                    .clicked()
                {
                    ui.memory_mut(|m| m.request_focus(crate::image_view::input_id()));
                    actions.push(Action::Image(ImageAction::Fork { turn: turn_id }));
                }
            });
        });
    });
}

/// The Copy button under a finished picture.
fn copy_picture(ctx: &egui::Context, state: &mut ImageState, path: &Path) {
    if let Err(failed) = crate::image_preview::copy(ctx, path) {
        state.error = Some(failed.to_owned());
    }
}

fn ended(ui: &mut egui::Ui, turn: &Turn, actions: &mut Vec<Action>) {
    ui.vertical(|ui| {
        let text = match (turn.status, turn.error.as_deref()) {
            (TurnStatus::Stopped, _) => "Stopped before the picture was finished.".to_owned(),
            (_, Some(error)) => format!("This picture could not be made: {error}"),
            _ => "This picture could not be made.".to_owned(),
        };
        ui.label(text);
        ui.add_space(theme::SP1);
        if button(
            ui,
            Button::new("Retry"),
            card_button_id("Retry", &turn.id),
            true,
        )
        .clicked()
        {
            actions.push(Action::Image(ImageAction::Retry {
                turn: turn.id.clone(),
            }));
        }
    });
}

/// A grey square where a picture cannot be shown.
fn missing(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(130.0, 130.0), Sense::hover());
    let p = theme::colors(ui);
    ui.painter()
        .rect_filled(rect, theme::RADIUS_CONTROL, Color32::from_gray(150));
    ui.painter().rect_stroke(
        rect,
        theme::RADIUS_CONTROL,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
}

/// Where a finished turn's picture is on disk.
pub(crate) fn picture_path(state: &ImageState, turn: &Turn) -> Option<PathBuf> {
    let dir = state.images_dir.clone()?;
    let conversation = state.current.as_ref()?;
    let file = &turn.result.as_ref()?.file;
    Store::new(dir).picture_path(&conversation.id, file).ok()
}

type Textures = HashMap<PathBuf, Option<TextureHandle>>;

/// The picture at `path`, decoded once (longest side [`SHOW`]); None when it cannot be read.
pub(crate) fn texture(ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
    let key = egui::Id::unique("image-textures");
    let cached = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Textures>(key)
            .get(path)
            .cloned()
    });
    if let Some(hit) = cached {
        return hit;
    }
    let loaded = load(ctx, path);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Textures>(key)
            .insert(path.to_path_buf(), loaded.clone());
    });
    loaded
}

fn load(ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
    let picture = image::open(path).ok()?.thumbnail(SHOW, SHOW).to_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw());
    Some(ctx.load_texture(
        path.display().to_string(),
        color,
        egui::TextureOptions::LINEAR,
    ))
}

#[cfg(test)]
#[path = "image_cards_tests.rs"]
mod tests;
