//! The bottom line of every right pane: Light | Dark and "Default".

use eframe::egui::{self, Response, Sense, vec2};

use super::{SEGMENT_HEIGHT, segmented_padded};
use crate::theme;

/// The bottom line of every right pane: the Light | Dark switch and, at the far right, the
/// "Default" button. True when that button was clicked. In a narrow pane both get less
/// padding, so they stay on one line.
pub fn theme_row(ui: &mut egui::Ui) -> bool {
    let text_width = |ui: &egui::Ui, text: &str| {
        let font = theme::medium(theme::TEXT_BODY);
        let color = ui.visuals().text_color();
        let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
        galley.size().x
    };
    let text: f32 = ["Light", "Dark", DEFAULT_LABEL]
        .iter()
        .map(|label| text_width(ui, label))
        .sum();
    // The sides of the padding share what the text, the switch's track and the gap leave.
    let gap = theme::SP1;
    let side = ((ui.available_width() - text - 6.0 - gap) / 6.0).clamp(2.0, theme::SP3);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        // The switch keeps its roomier look while there is space for it.
        theme_switch(ui, if side < theme::SP3 { side } else { theme::SP4 });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().button_padding.x = side;
            default_button(ui).clicked()
        })
        .inner
    })
    .inner
}

const DEFAULT_LABEL: &str = "Default";

pub(crate) fn default_button_id() -> egui::Id {
    egui::Id::unique("pane-default")
}

/// Puts the open tab's panes back to their default widths.
pub fn default_button(ui: &mut egui::Ui) -> Response {
    let response = ui
        .add(egui::Button::new(DEFAULT_LABEL).min_size(vec2(0.0, SEGMENT_HEIGHT)))
        .on_hover_text("Put this tab's panes back to their default widths");
    ui.interact(response.rect, default_button_id(), Sense::hover());
    response
}

/// The Light | Dark switch.
fn theme_switch(ui: &mut egui::Ui, side: f32) {
    let dark = ui.visuals().dark_mode;
    let clicked = segmented_padded(ui, &[("Light", !dark), ("Dark", dark)], side);
    if clicked[0].clicked() {
        ui.ctx().set_theme(egui::ThemePreference::Light);
    }
    if clicked[1].clicked() {
        ui.ctx().set_theme(egui::ThemePreference::Dark);
    }
}
