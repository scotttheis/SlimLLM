//! Personality choices.

use eframe::egui::ComboBox;

use super::*;

pub(super) fn prompt_picker(ui: &mut egui::Ui, state: &mut GuiState) {
    let mut chosen: Option<Option<usize>> = None;
    ComboBox::from_id_salt("prompt-picker")
        .width(ui.available_width())
        .selected_text(state.prompt_label())
        .show_ui(ui, |ui| {
            let none = state.chat.system_prompt.is_none();
            if ui.selectable_label(none, "(none)").clicked() {
                chosen = Some(None);
            }
            for (i, prompt) in state.presets.system_prompts.iter().enumerate() {
                let selected = state.chat.system_prompt.as_deref() == Some(prompt.prompt.as_str());
                if ui.selectable_label(selected, &prompt.name).clicked() {
                    chosen = Some(Some(i));
                }
            }
        });
    if let Some(index) = chosen {
        state.use_prompt(index);
    }
    ui.label(theme::muted(ui, state.prompt_preview()));
}
