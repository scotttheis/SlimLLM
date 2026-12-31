//! The tab switch at the left of the top bar: the Assistant, Chat, Audio and Images.

use eframe::egui::{self, Sense};

use crate::state::{GuiState, Tool};

pub(crate) fn tool_id(tool: Tool) -> egui::Id {
    egui::Id::unique(("tool-switch", tool.preference_name()))
}

/// Lists only the tabs this window has.
pub(crate) fn tool_selector(ui: &mut egui::Ui, state: &mut GuiState) {
    let mut tools = vec![(Tool::Assistant, "Assistant"), (Tool::Chat, "Chat")];
    #[cfg(feature = "audio")]
    if state.audio.enabled {
        tools.push((Tool::Audio, "Audio"));
    }
    if state.image.enabled {
        tools.push((Tool::Images, "Images"));
    }
    let items: Vec<(&str, bool)> = tools
        .iter()
        .map(|&(tool, label)| (label, state.tool == tool))
        .collect();
    let clicked = crate::view_widgets::segmented(ui, &items);
    for (&(tool, _), response) in tools.iter().zip(&clicked) {
        ui.interact(response.rect, tool_id(tool), Sense::hover());
        if response.clicked() {
            state.select_tool(tool);
        }
    }
    crate::view_widgets::bar_divider(ui);
}
