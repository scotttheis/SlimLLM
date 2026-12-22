//! The only message about the engine: a start that failed, with the reason and Retry. It
//! sits under the top bar so it is seen in every tool and with the side panels hidden.

use eframe::egui::{self, RichText};

use crate::state::{Action, GuiState};
use crate::theme;

const MAX_REASON_HEIGHT: f32 = 140.0;

pub(crate) fn retry_id() -> egui::Id {
    egui::Id::unique("retry-engine")
}

pub(crate) fn failure_panel(ui: &mut egui::Ui, state: &GuiState, actions: &mut Vec<Action>) {
    let Some(failure) = state.engine.failure.as_deref() else {
        return;
    };
    egui::Panel::top("engine-failure")
        .frame(theme::panel_frame(ui))
        .show(ui, |ui| {
            crate::view_widgets::notice(ui, crate::view_widgets::Tone::Danger, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt("engine-failure-scroll")
                    .max_height(MAX_REASON_HEIGHT)
                    .show(ui, |ui| {
                        let color = theme::colors(ui).danger;
                        ui.label(RichText::new(failure).size(theme::TEXT_SMALL).color(color));
                    });
                let button = ui.add(theme::primary_button(ui, "Retry"));
                ui.interact(button.rect, retry_id(), egui::Sense::hover());
                if button.clicked() {
                    actions.push(Action::RetryEngine);
                }
            });
        });
}
