//! Editing a message in place and the menus on a message.

use super::*;

/// The answer's text as an editable box inside its bubble, with Save and Cancel.
pub(super) fn edit_in_place(ui: &mut egui::Ui, edit: &mut EditUi, note: &str) {
    let Some((_, text)) = edit.editing.as_mut() else {
        return;
    };
    let response = crate::spell_ui::text_edit(ui, text, edit.spelling, |box_| {
        box_.desired_width(f32::INFINITY)
            .desired_rows(4)
            .lock_focus(true)
    });
    focus_when_opened(ui, &response);
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            *edit.finish = Some(true);
        }
        if ui.button("Cancel").clicked() {
            *edit.finish = Some(false);
        }
    });
    ui.label(theme::muted(ui, note));
}

/// Gives a newly opened edit box the keyboard, once. After that the focus follows the
/// clicks, so the message box can be typed in while the edit stays open.
fn focus_when_opened(ui: &egui::Ui, response: &egui::Response) {
    let id = egui::Id::unique("edit-box-drawn");
    let pass = ui.ctx().cumulative_pass_nr();
    let last: Option<u64> = ui.data(|d| d.get_temp(id));
    if last.is_none_or(|last| pass > last + 1) {
        response.request_focus();
    }
    ui.data_mut(|d| d.insert_temp(id, pass));
}

/// The dropdown under a user message.
pub(super) fn line_menu(ui: &mut egui::Ui, edit: &mut EditUi, index: usize) {
    ui.scope(|ui| {
        // A plain ellipsis, no frame.
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            state.weak_bg_fill = Color32::TRANSPARENT;
            state.bg_stroke = egui::Stroke::NONE;
        }
        let dots = RichText::new("…").size(theme::TEXT_TITLE);
        ui.menu_button(dots, |ui| {
            if ui.button("Edit").clicked() {
                *edit.begin = Some(index);
                ui.close();
            }
            let redo = ui
                .add_enabled(edit.redo_blocked.is_none(), egui::Button::new("Redo"))
                .on_hover_text("Ask again from here")
                .on_disabled_hover_text(edit.redo_blocked.unwrap_or_default());
            if redo.clicked() {
                *edit.redo = Some(index);
                ui.close();
            }
            if ui.button("Remove").clicked() {
                *edit.remove = Some(index);
                ui.close();
            }
        })
        .response
        .on_hover_text("Edit, redo or remove");
    });
}

/// Right-click menu on a message: copy, and the same edit actions as the buttons.
pub(super) fn line_context_menu(
    ui: &mut egui::Ui,
    line: &ChatLine,
    edit: &mut EditUi,
    index: usize,
) {
    if ui.button("Copy").clicked() {
        ui.ctx().copy_text(line.text.clone());
        ui.close();
    }
    let code: Vec<&str> = line
        .text
        .split("```")
        .skip(1)
        .step_by(2)
        .map(|part| {
            let body = part.split_once('\n').map_or(part, |(_, rest)| rest);
            body.trim_end_matches('\n')
        })
        .collect();
    if !code.is_empty() && ui.button("Copy code").clicked() {
        ui.ctx().copy_text(code.join("\n\n"));
        ui.close();
    }
    if !edit.can_edit || edit.editing.is_some() {
        return;
    }
    ui.separator();
    if ui.button("Edit").clicked() {
        *edit.begin = Some(index);
        ui.close();
    }
    let redo = ui
        .add_enabled(edit.redo_blocked.is_none(), egui::Button::new("Redo"))
        .on_hover_text("Ask again from here")
        .on_disabled_hover_text(edit.redo_blocked.unwrap_or_default());
    if redo.clicked() {
        *edit.redo = Some(index);
        ui.close();
    }
    if edit.can_resume_answer {
        let resume = ui
            .button("Continue this answer")
            .on_hover_text("Write on from where it stopped");
        if resume.clicked() {
            *edit.resume = true;
            ui.close();
        }
    }
    if ui.button("Remove").clicked() {
        *edit.remove = Some(index);
        ui.close();
    }
}

/// Right-click menu on a message bubble. Opens on a right click anywhere on the bubble
/// without sitting over the widgets inside it.
pub(super) fn message_menu(
    ui: &mut egui::Ui,
    bubble: &egui::Response,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let right_click = ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary))
        && ui.rect_contains_pointer(bubble.rect);
    egui::Popup::menu(bubble)
        .open_memory(right_click.then_some(egui::SetOpenCommand::Bool(true)))
        .at_pointer_fixed()
        .show(contents);
}

#[cfg(test)]
#[path = "view_feed_edit_tests.rs"]
mod tests;
