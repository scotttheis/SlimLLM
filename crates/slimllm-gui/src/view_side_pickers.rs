//! Load mode, sampler preset and system prompt choices.

use super::*;

/// Length / Smart: reload the model with the longest context that fits, or a shorter one
/// with a full-quality cache. Both restart the engine.
pub(super) fn mode_buttons(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.can_set_load_mode {
        return;
    }
    use slimllm_core::config::LoadMode;
    ui.add_space(theme::SP1);
    let width = ((ui.available_width() - 2.0 * theme::SP2) / 3.0).floor();
    let size = egui::vec2(width, 28.0);
    let idle = !state.engine_busy();
    ui.horizontal(|ui| {
        let length = ui
            .add_enabled(idle, Button::new("Length").min_size(size))
            .on_hover_text(
                "Reload with the longest context your graphics card can hold (8-bit cache, engine picks the size). The engine restarts.",
            );
        if length.clicked() {
            actions.extend(state.request_load_mode(LoadMode::Length));
        }
        let middle = ui
            .add_enabled(idle, Button::new("Default").min_size(size))
            .on_hover_text(
                "Reload with a middle setting: 32768 context and an 8-bit cache. The engine restarts.",
            );
        if middle.clicked() {
            actions.extend(state.request_load_mode(LoadMode::Balanced));
        }
        let smart = ui
            .add_enabled(idle, Button::new("Smart").min_size(size))
            .on_hover_text(
                "Reload with a shorter context (8192) and a full-quality cache, for more careful answers. The engine restarts.",
            );
        if smart.clicked() {
            actions.extend(state.request_load_mode(LoadMode::Smart));
        }
    });
}

pub(super) fn preset_picker(ui: &mut egui::Ui, state: &mut GuiState) {
    let current = state.chat.preset.clone();
    let mut chosen: Option<Option<usize>> = None;
    ComboBox::from_id_salt("preset-picker")
        .width(ui.available_width())
        .selected_text(current.as_deref().unwrap_or("(none)"))
        .show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), "(none)").clicked() {
                chosen = Some(None);
            }
            for (i, preset) in state.presets.presets.iter().enumerate() {
                let selected = current.as_deref() == Some(preset.name.as_str());
                if ui.selectable_label(selected, &preset.name).clicked() {
                    chosen = Some(Some(i));
                }
            }
        });
    if let Some(index) = chosen {
        state.use_preset(index);
    }
    let values = state.preset_values();
    ui.label(theme::muted(
        ui,
        if values.is_empty() {
            "Server defaults".to_owned()
        } else {
            values
        },
    ));
}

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
