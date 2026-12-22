//! The personality editor: choose the chat's personality, add, edit, delete.

use eframe::egui::{self, RichText, TextEdit};

use crate::state::{Action, GuiState};
use crate::theme;

/// The editor as a dropdown section of the side panel (open while `preset_window` is set).
pub fn presets_dropdown(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let was_open = state.preset_window.is_some();
    let response = egui::CollapsingHeader::new("Edit personalities")
        .id_salt("presets-dropdown")
        .open(Some(was_open))
        .show(ui, |ui| contents(ui, state, actions));
    if response.header_response.clicked() {
        state.preset_window = if was_open {
            None
        } else {
            Some(Default::default())
        };
    }
}

fn contents(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let Some(window) = state.preset_window.as_mut() else {
        return;
    };
    if let Some(error) = &window.error {
        ui.label(RichText::new(error).color(theme::colors(ui).danger));
    }
    if window.form.is_some() {
        form(ui, state, actions);
    } else {
        list(ui, state, actions);
    }
}

fn form(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let Some(form) = state.preset_window.as_mut().and_then(|w| w.form.as_mut()) else {
        return;
    };
    egui::Grid::new("preset-form")
        .num_columns(2)
        .show(ui, |ui| {
            for (label, value) in &mut form.fields {
                ui.label(if *label == "prompt" {
                    "personality"
                } else {
                    *label
                });
                if *label == "prompt" {
                    ui.add(
                        TextEdit::multiline(value)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY)
                            .hint_text("How the model should behave and talk"),
                    );
                } else {
                    ui.add(TextEdit::singleline(value).desired_width(f32::INFINITY));
                }
                ui.end_row();
            }
        });
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            actions.extend(state.save_form());
        }
        if ui.button("Cancel").clicked()
            && let Some(window) = state.preset_window.as_mut()
        {
            window.form = None;
            window.error = None;
        }
    });
}

fn list(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let names: Vec<String> = state
        .presets
        .system_prompts
        .iter()
        .map(|p| format!("{}  {}", p.name, p.description))
        .collect();
    let current = state.chat.system_prompt.as_ref().and_then(|t| {
        state
            .presets
            .system_prompts
            .iter()
            .position(|p| &p.prompt == t)
    });
    ui.label("Click one to use it in this chat.");
    if ui.selectable_label(current.is_none(), "(none)").clicked() {
        state.use_prompt(None);
    }
    let confirm = state.preset_window.as_ref().and_then(|w| w.confirm_delete);
    for (i, name) in names.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.selectable_label(current == Some(i), name).clicked() {
                state.use_prompt(Some(i));
            }
            if confirm == Some(i) {
                if ui.button("Really delete").clicked() {
                    actions.extend(state.delete_item(i));
                }
                if ui.button("Keep").clicked()
                    && let Some(window) = state.preset_window.as_mut()
                {
                    window.confirm_delete = None;
                }
            } else {
                if ui.small_button("Edit").clicked() {
                    state.edit_item(Some(i));
                }
                if ui.small_button("Delete").clicked()
                    && let Some(window) = state.preset_window.as_mut()
                {
                    window.confirm_delete = Some(i);
                }
            }
        });
    }
    ui.separator();
    if ui.button("Add").clicked() {
        state.edit_item(None);
    }
}
