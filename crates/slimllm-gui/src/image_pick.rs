//! "Edit this": the next message changes a picture further up instead of the latest one.

use eframe::egui::{self, Button, Sense, vec2};
use slimllm_image::store_types::{Turn, TurnStatus};

use crate::image_cards::{button, card_button_id, picture_path, texture};
use crate::image_state::ImageState;
use crate::theme;

/// Side of the picture shown over the prompt box.
const SIDE: f32 = 44.0;

pub(crate) const LABEL: &str = "Edit this";

/// The × beside the picked picture.
pub(crate) fn clear_id() -> egui::Id {
    egui::Id::unique("image-pick-clear")
}

impl ImageState {
    /// The picked picture's turn, while the open chat still has it.
    pub(crate) fn picked_turn(&self) -> Option<&Turn> {
        let picked = self.picked.as_deref()?;
        let turns = &self.current.as_ref()?.turns;
        let turn = turns.iter().find(|turn| turn.id == picked)?;
        (turn.status == TurnStatus::Done).then_some(turn)
    }

    /// Picks the picture of `turn`; picking it again lets it go.
    pub(crate) fn pick(&mut self, turn: &str) {
        self.picked = (self.picked.as_deref() != Some(turn)).then(|| turn.to_owned());
        self.start_fresh &= self.picked.is_none();
    }

    /// The picked turn for the message that leaves now; the one after it goes on from the
    /// newest picture again.
    pub(crate) fn take_picked(&mut self) -> Option<String> {
        let turn = self.picked_turn().map(|turn| turn.id.clone());
        self.picked = None;
        turn
    }
}

/// The button under a finished picture.
pub(crate) fn pick_button(ui: &mut egui::Ui, state: &mut ImageState, turn: &Turn) {
    let on = state.picked.as_deref() == Some(turn.id.as_str());
    let hover = if on {
        "Your next message changes this picture. Press again to go on from the newest one."
    } else {
        "Your next message changes this picture instead of the newest one"
    };
    let id = card_button_id(LABEL, &turn.id);
    if button(ui, Button::new(LABEL).selected(on), id, true)
        .on_hover_text(hover)
        .clicked()
    {
        state.pick(&turn.id);
        ui.memory_mut(|m| m.request_focus(crate::image_view::input_id()));
    }
}

/// Over the prompt box: which picture the next message changes.
pub(crate) fn picked_note(ui: &mut egui::Ui, state: &mut ImageState) {
    let Some(turn) = state.picked_turn() else {
        return;
    };
    let path = picture_path(state, turn);
    let mut clear = false;
    ui.horizontal(|ui| {
        if let Some(path) = &path
            && let Some(texture) = texture(ui.ctx(), path)
        {
            let picture = egui::Image::from_texture(&texture).max_size(vec2(SIDE, SIDE));
            let shown = ui.add(picture.sense(Sense::click()));
            if let Some(failed) = crate::image_preview::clickable(shown, path, "picked") {
                state.error = Some(failed.to_owned());
            }
        }
        ui.label(theme::muted(ui, "Editing this picture"));
        clear = button(ui, Button::new("×").small(), clear_id(), true)
            .on_hover_text("Go on from the newest picture")
            .clicked();
    });
    if clear {
        state.picked = None;
    }
    ui.add_space(theme::SP2);
}

#[cfg(test)]
#[path = "image_pick_tests.rs"]
mod tests;
