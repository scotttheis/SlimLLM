//! Renaming an Audio model in its picker card.

use super::*;

/// A small Rename link under the picker for the chosen model; the id never changes.
pub(super) fn model_rename(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let Some(id) = state.audio.selected_model.clone() else {
        return;
    };
    if let Some((editing, text)) = state.audio.renaming_model.as_mut()
        && *editing == id
    {
        let edit = ui.add(
            egui::TextEdit::singleline(text)
                .desired_width(ui.available_width())
                .hint_text("Name this model"),
        );
        ui.interact(
            edit.rect,
            crate::audio_narr_view_ids::model_rename_id(),
            egui::Sense::hover(),
        );
        ui.add_space(theme::SP1);
        let button_size = theme::CONTROL_HEIGHT - theme::SP1;
        let button_row_width = ui.available_width();
        let save_clicked = ui
            .allocate_ui_with_layout(
                vec2(button_row_width, button_size),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| model_name_save_button(ui).clicked(),
            )
            .inner;
        if !save_clicked {
            edit.request_focus();
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            state.audio.renaming_model = None;
        } else if save_clicked
            || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
        {
            let name = text.clone();
            state.audio.renaming_model = None;
            actions.push(Action::Audio(
                crate::audio_state::AudioAction::RenameModel { id, name },
            ));
        }
        return;
    }
    let current = state.audio.model_label(&id);
    if ui.small_button("Rename").clicked() {
        state.audio.renaming_model = Some((id, current));
    }
}

pub(super) fn model_name_save_button(ui: &mut egui::Ui) -> egui::Response {
    let title = "Save model name";
    let size = theme::CONTROL_HEIGHT - theme::SP1;
    let response = ui.add(Button::new("").min_size(vec2(size, size)));
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), title));

    let stroke = Stroke::new(1.4, ui.style().interact(&response).fg_stroke.color);
    let center = response.rect.center();
    let point = |x, y| center + vec2(x, y);
    let path = |points: &[(f32, f32)]| {
        ui.painter().add(Shape::line(
            points.iter().map(|&(x, y)| point(x, y)).collect(),
            stroke,
        ));
    };
    path(&[
        (-6., -6.),
        (3., -6.),
        (6., -3.),
        (6., 6.),
        (-6., 6.),
        (-6., -6.),
    ]);
    path(&[(-2.5, -6.), (-2.5, -2.), (2.5, -2.), (2.5, -5.)]);
    path(&[(-3., 1.), (3., 1.), (3., 6.), (-3., 6.), (-3., 1.)]);

    response.on_hover_text(title)
}
