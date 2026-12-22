//! The Assistant tab: the conversation on the left (Chat's own `view::column`, not a second
//! one) and the character in the center, with the full-access button under it.

use eframe::egui::{self, Align2, FontId, Pos2, Rect, Shape, pos2, vec2};

use crate::prefs::{PaneWidths, edge_drag_ended, remember_width};
use crate::state::GuiState;
use crate::theme;

const PANEL: &str = "assistant-left";
/// Room kept under the character for the button, Rename and one line of text.
const CONTROLS_HEIGHT: f32 = 104.0;

/// The conversation's panel. The character always keeps its own room, and the settings pane
/// too while it is shown.
pub fn chat_panel(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    contents: impl FnOnce(&mut egui::Ui, &mut GuiState),
) {
    let side = if state.show_side {
        theme::RIGHT_MIN
    } else {
        0.0
    };
    let lo = theme::CENTER_MIN;
    let hi =
        (ui.available_width() - theme::CHARACTER_MIN - side).clamp(lo, theme::ASSISTANT_CHAT_MAX);
    let default = theme::ASSISTANT_CHAT_WIDTH.min(hi);
    let saved = state.pane_widths.assistant_left.map(|w| w.min(hi));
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

/// The character and the controls under it.
pub fn central(ui: &mut egui::Ui, state: &mut GuiState) {
    let space = ui.available_rect_before_wrap();
    let split = (space.bottom() - CONTROLS_HEIGHT).max(space.top());
    let stage = Rect::from_min_max(space.min, pos2(space.right(), split));
    let controls = Rect::from_min_max(pos2(space.left(), split), space.max);
    let words = match &state.avatar.chosen {
        Some(name) => format!("{name} will stand here"),
        None => "Choose an avatar under Personality".to_owned(),
    };
    placeholder(ui, stage, &words);
    ui.scope_builder(egui::UiBuilder::new().max_rect(controls), |ui| {
        ui.vertical_centered(|ui| {
            crate::view_switches::assistant_button(ui, state);
            let line = if state.switches.assistant {
                "Full access is on for messages sent from this tab."
            } else {
                "Full access is off."
            };
            ui.label(theme::muted(ui, line));
        });
    });
    // The panel keeps the width it was given, whatever is in it.
    ui.advance_cursor_after_rect(space);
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
    painter.text(
        middle + vec2(0.0, size * 0.55 + theme::SP4),
        Align2::CENTER_TOP,
        words,
        FontId::proportional(theme::TEXT_BODY),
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
