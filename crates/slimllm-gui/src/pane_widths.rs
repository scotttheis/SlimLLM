//! Side-pane widths: what is saved for each tab, and putting one tab's panes back to their
//! default widths (the "Default" button and the MCP tool `reset_pane_widths`).

use eframe::egui::{self, containers::panel::PanelState};
use serde::{Deserialize, Serialize};
use slimllm_core::panes::PaneTab;

use crate::theme::{
    self, AUDIO_LEFT_MAX, AUDIO_LEFT_MIN, RIGHT_MAX, RIGHT_MIN, SIDE_MAX, SIDE_MIN,
};

/// Widths (points, including the frame) of the side panes; `None` means the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneWidths {
    pub chats: Option<f32>,
    pub audio_left: Option<f32>,
    pub images_list: Option<f32>,
    pub chat_side: Option<f32>,
    pub audio_side: Option<f32>,
    pub images_side: Option<f32>,
}

/// The egui ids of a tab's panes.
fn panel_names(tab: PaneTab) -> [&'static str; 2] {
    match tab {
        PaneTab::Chat | PaneTab::Voice => ["chats", "side"],
        PaneTab::Audio => ["audio-controls", "audio-side"],
        PaneTab::Images => ["images-list", "images-side"],
    }
}

impl PaneWidths {
    /// The width a pane should open at: the saved one if it fits the pane's limits, otherwise
    /// `default`.
    pub fn open_width(saved: Option<f32>, min: f32, max: f32, default: f32) -> f32 {
        saved
            .filter(|w| w.is_finite() && (min..=max).contains(w))
            .unwrap_or(default)
    }

    /// Only usable widths are kept; a broken saved value is dropped.
    pub(super) fn cleaned(self) -> Self {
        let keep =
            |w: Option<f32>, lo: f32, hi: f32| w.filter(|w| w.is_finite() && (lo..=hi).contains(w));
        Self {
            chats: keep(self.chats, SIDE_MIN, SIDE_MAX),
            audio_left: keep(self.audio_left, AUDIO_LEFT_MIN, AUDIO_LEFT_MAX),
            images_list: keep(self.images_list, SIDE_MIN, SIDE_MAX),
            chat_side: keep(self.chat_side, RIGHT_MIN, RIGHT_MAX),
            audio_side: keep(self.audio_side, RIGHT_MIN, RIGHT_MAX),
            images_side: keep(self.images_side, RIGHT_MIN, RIGHT_MAX),
        }
    }

    /// Forgets the saved widths of one tab; the other tabs keep theirs.
    pub fn reset(&mut self, tab: PaneTab) {
        for key in tab.keys() {
            let slot = match *key {
                "chats" => &mut self.chats,
                "chat_side" => &mut self.chat_side,
                "audio_left" => &mut self.audio_left,
                "audio_side" => &mut self.audio_side,
                "images_list" => &mut self.images_list,
                "images_side" => &mut self.images_side,
                _ => continue,
            };
            *slot = None;
        }
    }
}

/// Carries out the asked-for resets: forgets the saved widths and egui's memory of those
/// panes, so they open at their defaults on the next frame. Call after the panes were drawn,
/// with the `Ui` they were drawn in.
pub fn apply_resets(ui: &egui::Ui, widths: &mut PaneWidths, asked: &mut Vec<PaneTab>) {
    if asked.is_empty() {
        return;
    }
    for tab in asked.drain(..) {
        widths.reset(tab);
        for name in panel_names(tab) {
            let id = ui.scope_id().with_salt(egui::IdSalt::new(name));
            ui.ctx().data_mut(|d| d.remove::<PanelState>(id));
        }
    }
    ui.ctx().request_repaint();
}

/// After a drag ends (the mouse button comes up), a pane whose width changed keeps that width
/// for next time. Nothing is recorded during the drag itself.
pub fn remember_width(ui: &egui::Ui, slot: &mut Option<f32>, default: f32, width: f32) {
    if !ui.input(|i| i.pointer.any_released()) || !width.is_finite() {
        return;
    }
    let width = width.round();
    if (width - slot.unwrap_or(default)).abs() >= 1.0 {
        *slot = Some(width);
    }
}

/// A right pane: opens at its saved width, can be hidden, and remembers a dragged width.
/// Only a drag of its edge counts: these panes also widen by themselves to fit their contents,
/// and that must not become the saved width.
pub fn right_pane(
    ui: &mut egui::Ui,
    name: &'static str,
    saved: &mut Option<f32>,
    open: &mut bool,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let available = ui.available_width();
    let show = *open && available >= theme::RIGHT_MIN + theme::CENTER_MIN;
    let (lo, hi) = (
        theme::RIGHT_MIN,
        (available - theme::CENTER_MIN).clamp(theme::RIGHT_MIN, RIGHT_MAX),
    );
    // egui's id for this panel's resize edge (`containers/panel.rs`).
    let edge = ui
        .scope_id()
        .with_salt(egui::IdSalt::new(name))
        .with("__resize");
    let mut shown_now = show;
    let shown = egui::Panel::right(name)
        .default_size(PaneWidths::open_width(*saved, lo, hi, theme::RIGHT_WIDTH))
        .size_range(lo..=hi)
        .frame(theme::panel_frame(ui))
        .show_collapsible(ui, &mut shown_now, contents);
    if show && !shown_now {
        *open = false;
    }
    if let Some(shown) = shown
        && *open
        && ui
            .ctx()
            .read_response(edge)
            .is_some_and(|r| r.drag_stopped())
    {
        remember_width(ui, saved, theme::RIGHT_WIDTH, shown.response.rect.width());
    }
}

#[cfg(test)]
#[path = "pane_widths_tests.rs"]
mod tests;
