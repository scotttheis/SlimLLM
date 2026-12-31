//! The Assistant tab: the conversation on the left (Chat's own `view::column`, not a second
//! one) and the character in the center, with the message box under it.

use eframe::egui::containers::panel::PanelState;
use eframe::egui::{self, FontId, Pos2, Rect, Shape, vec2};
use slimllm_avatar::Mood;

use crate::audio_metal::{Icon, KEY, picture_key};
use crate::prefs::{PaneWidths, edge_drag_ended, remember_width};
use crate::state::{Action, GuiState, Role};
use crate::theme;

const PANEL: &str = "assistant-left";

/// The conversation's panel. The character always keeps its own room, and the settings pane
/// too while it is shown, with the one beside it.
pub fn chat_panel(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    contents: impl FnOnce(&mut egui::Ui, &mut GuiState),
) {
    // The settings pane, and the personality's beside it while that is open.
    let side = match (state.show_side, state.avatar.personas.open) {
        (false, _) => 0.0,
        (true, false) => theme::RIGHT_MIN,
        (true, true) => 2.0 * theme::RIGHT_MIN,
    };
    let lo = theme::CENTER_MIN;
    let hi =
        (ui.available_width() - theme::CHARACTER_WIDTH - side).clamp(lo, theme::ASSISTANT_CHAT_MAX);
    let default = theme::ASSISTANT_CHAT_WIDTH.min(hi);
    let saved = state.pane_widths.assistant_left.map(|w| w.min(hi));
    // egui keeps a width that was once squeezed by a small window. Only a drag may change it,
    // so outside a drag the pane opens afresh.
    if ui.input(|i| !i.pointer.any_down() && !i.pointer.any_released()) {
        let id = ui.scope_id().with_salt(egui::IdSalt::new(PANEL));
        ui.ctx().data_mut(|data| data.remove::<PanelState>(id));
    }
    let shown = egui::Panel::left(PANEL)
        .default_size(PaneWidths::open_width(saved, lo, hi, default))
        .size_range(lo..=hi)
        .frame(theme::canvas_frame(ui))
        .show(ui, |ui| contents(ui, state));
    if edge_drag_ended(ui, PANEL) {
        let width = shown.response.rect.width();
        let slot = &mut state.pane_widths.assistant_left;
        remember_width(ui, slot, theme::ASSISTANT_CHAT_WIDTH, width);
    }
}

pub(crate) fn new_chat_id() -> egui::Id {
    egui::Id::unique("slimllm-assistant-new-chat")
}

pub(crate) fn history_button_id() -> egui::Id {
    egui::Id::unique("slimllm-assistant-history")
}

/// The foot of the left pane: "New Chat", and "History" in the right corner. While the saved
/// chats show, "+ New chat" is above them. Call it before what takes the rest.
pub fn foot(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let edge = egui::Stroke::new(1.5, theme::colors(ui).accent);
    egui::Panel::bottom("assistant-new-chat")
        .frame(egui::Frame::new().inner_margin(theme::SP2 as i8))
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if !state.avatar.history_open {
                    let button = ui.add(egui::Button::new("New Chat").stroke(edge));
                    ui.interact(button.rect, new_chat_id(), egui::Sense::hover());
                    if button.on_hover_text("Start a new chat").clicked() {
                        actions.extend(state.new_chat());
                    }
                }
                let right = egui::Layout::right_to_left(egui::Align::Center);
                ui.with_layout(right, |ui| {
                    let open = &mut state.avatar.history_open;
                    let button = egui::Button::new("History").stroke(edge).selected(*open);
                    let button = ui.add(button);
                    ui.interact(button.rect, history_button_id(), egui::Sense::hover());
                    if button.on_hover_text("Your saved chats").clicked() {
                        *open = !*open;
                        state.avatar_view.closet_open = false;
                    }
                });
            });
        });
}

impl GuiState {
    /// The face the avatar wears for what the app is doing now.
    pub(crate) fn mood(&self) -> Mood {
        if self.streaming.is_some() {
            let answered = self.lines.last().is_some_and(|line| !line.text.is_empty())
                && self
                    .lines
                    .last()
                    .is_some_and(|line| line.role == Role::Assistant);
            return if answered {
                Mood::Answering
            } else {
                Mood::Thinking
            };
        }
        // Voice may still be reading it out.
        if self.avatar_view.lips.is_empty() {
            self.answer_end
        } else {
            Mood::Answering
        }
    }
}

/// The character and the message box under it.
pub fn central(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let space = ui.available_rect_before_wrap();
    state.use_personality();
    state.avatar_view.mood = state.mood();
    state.avatar_view.step(ui.ctx(), state.avatar.source());
    let (behind, wait) = state.avatar.background.step(std::time::Instant::now());
    state.avatar_view.behind = behind;
    if let Some(wait) = wait {
        ui.ctx().request_repaint_after(wait);
    }
    // The character's picture fills the whole column and the message box lies over it, so the
    // box sits on the background. Drawn first, so that the box's controls are on top.
    let shown = state.avatar_view.show(ui, space);
    if shown {
        follow_key(ui, state, space);
        // The closet's key is the one nearer to the closet.
        let corner = crate::avatar_closet_panel::key(ui, state, space);
        crate::avatar_gesture_panel::show(ui, state, space, corner);
    }
    crate::view::input_panel(ui, state, actions, theme::SP4);
    // What is left above the message box.
    let stage = ui.available_rect_before_wrap();
    if shown {
        crate::avatar_lighting::show(ui, state, stage, space);
    } else {
        placeholder(ui, stage, &words(state));
    }
    // The panel keeps the width it was given, whatever is in it.
    ui.advance_cursor_after_rect(space);
}

pub(crate) fn follow_id() -> egui::Id {
    egui::Id::unique("slimllm-avatar-follow")
}

/// The key in the character's upper right corner: whether it looks at the mouse.
fn follow_key(ui: &mut egui::Ui, state: &mut GuiState, stage: Rect) {
    let corner = stage.right_top() + vec2(-theme::SP3 - KEY.x, theme::SP3);
    let place = Rect::from_min_size(corner, KEY);
    let ignored = state.avatar_view.ignore_mouse;
    let mut over = ui.new_child(egui::UiBuilder::new().max_rect(place));
    let key = picture_key(&mut over, Icon::Mouse, !ignored).on_hover_text(if ignored {
        "Looks at you. Press to let it follow the mouse."
    } else {
        "Follows the mouse. Press to make it look at you."
    });
    ui.interact(key.rect, follow_id(), egui::Sense::hover());
    if key.clicked() {
        state.avatar_view.ignore_mouse = !ignored;
    }
}

/// What to say while there is no character to see.
fn words(state: &GuiState) -> String {
    let Some(name) = &state.avatar.chosen else {
        return "Choose an avatar in the right pane".to_owned();
    };
    if let Some(error) = state.avatar_view.error() {
        format!("{name} cannot be shown.\n{error}")
    } else if state.avatar.source().is_none() {
        format!("{name}'s file is no longer in the avatars folder.")
    } else {
        format!("Loading {name}…")
    }
}

/// A faint figure where the character will stand.
fn placeholder(ui: &egui::Ui, stage: Rect, words: &str) {
    let colors = theme::colors(ui);
    let painter = ui.painter().with_clip_rect(stage);
    let size = (stage.width().min(stage.height()) * 0.32).min(150.0);
    let middle = stage.center() - vec2(0.0, size * 0.25);
    let ink = colors.muted.gamma_multiply(0.22);
    let head = size * 0.27;
    painter.circle_filled(middle - vec2(0.0, size * 0.38), head, ink);
    painter.add(Shape::convex_polygon(
        shoulders(middle + vec2(0.0, size * 0.55), size * 0.5),
        ink,
        egui::Stroke::NONE,
    ));
    let mut text = egui::text::LayoutJob::simple(
        words.to_owned(),
        FontId::proportional(theme::TEXT_BODY),
        colors.muted,
        stage.width() - 2.0 * theme::SP4,
    );
    text.halign = egui::Align::Center;
    let text = painter.layout_job(text);
    painter.galley(
        middle + vec2(0.0, size * 0.55 + theme::SP4),
        text,
        colors.muted,
    );
}

/// The upper half of a circle, flat at the bottom.
fn shoulders(bottom: Pos2, radius: f32) -> Vec<Pos2> {
    (0..=32_u8)
        .map(|step| {
            let angle = std::f32::consts::PI * (1.0 + f32::from(step) / 32.0);
            bottom + radius * vec2(angle.cos(), angle.sin())
        })
        .collect()
}

#[cfg(test)]
#[path = "assistant_view_tests.rs"]
mod tests;
