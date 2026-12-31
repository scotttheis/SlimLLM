//! The proposal card: "Did you mean to draw this?" with the prompt the chat model wrote.

use eframe::egui::{self, Frame, Margin, Sense};

use crate::state::{Action, GuiState};
use crate::theme;

/// What was pressed on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Yes,
    Change,
    Cancel,
}

pub(crate) fn yes_id(index: usize) -> egui::Id {
    egui::Id::unique(("slimllm-picture-yes", index))
}

pub(crate) fn change_id(index: usize) -> egui::Id {
    egui::Id::unique(("slimllm-picture-change", index))
}

pub(crate) fn cancel_id(index: usize) -> egui::Id {
    egui::Id::unique(("slimllm-picture-cancel", index))
}

/// Draws the card inside a chat bubble. Only the newest unanswered one has `buttons`.
pub(crate) fn card(ui: &mut egui::Ui, index: usize, prompt: &str, buttons: bool) -> Option<Choice> {
    let colors = theme::colors(ui);
    ui.label(theme::strong("Did you mean to draw this?"));
    ui.add_space(theme::SP1);
    Frame::new()
        .fill(colors.canvas)
        .stroke(egui::Stroke::new(1.0, colors.border))
        .corner_radius(theme::RADIUS_CONTROL)
        .inner_margin(Margin::symmetric(theme::SP3 as i8, theme::SP2 as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(egui::Label::new(prompt).wrap());
        });
    if !buttons {
        return None;
    }
    let mut choice = None;
    ui.add_space(theme::SP2);
    ui.horizontal_wrapped(|ui| {
        let yes = theme::primary_button(ui, "Yes, draw it");
        let yes = ui.add(yes);
        ui.interact(yes.rect, yes_id(index), Sense::hover());
        if yes.clicked() {
            choice = Some(Choice::Yes);
        }
        let change = ui.button("Change");
        ui.interact(change.rect, change_id(index), Sense::hover());
        if change.clicked() {
            choice = Some(Choice::Change);
        }
        let cancel = ui.button("Cancel").on_hover_text("Do not draw this");
        ui.interact(cancel.rect, cancel_id(index), Sense::hover());
        if cancel.clicked() {
            choice = Some(Choice::Cancel);
        }
    });
    choice
}

/// What a press on the open card (line `at`) does.
pub(crate) fn apply(
    ui: &egui::Ui,
    state: &mut GuiState,
    actions: &mut Vec<Action>,
    choice: Choice,
    at: usize,
    prompt: String,
) {
    match choice {
        Choice::Yes => actions.push(Action::DrawPicture(prompt)),
        Choice::Cancel => state.cancel_picture(),
        Choice::Change => {
            state.picture_change = state.lines[at].tool.as_ref().map(|t| t.call_id.clone());
            ui.memory_mut(|m| m.request_focus(crate::view_input::input_id()));
        }
    }
}

#[cfg(test)]
#[path = "view_picture_tests.rs"]
mod tests;
