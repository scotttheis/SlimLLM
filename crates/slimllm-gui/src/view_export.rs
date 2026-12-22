//! The small area at the bottom of the chats panel: export the open chat.

use eframe::egui::{self, Button, RichText};

use crate::export::ExportStyle;
use crate::state::{Action, GuiState};
use crate::theme;

/// Drawn inside a card, which gives it its padding.
pub fn export_area(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let label = if state.export.open {
        "Export  \u{25BE}"
    } else {
        "Export..."
    };
    let width = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
    ui.horizontal(|ui| {
        if ui
            .add(Button::new(label).min_size(egui::vec2(width, 28.0)))
            .on_hover_text("Save this chat to your Downloads folder")
            .clicked()
        {
            state.export.open = !state.export.open;
            state.export.message = None;
        }
        if ui
            .add(Button::new("Import...").min_size(egui::vec2(width, 28.0)))
            .on_hover_text("Add chats from .json or .txt files, from any folder")
            .clicked()
        {
            actions.push(Action::ImportChats);
        }
    });
    if let Some(message) = &state.import_message {
        let color = theme::colors(ui).muted;
        ui.label(RichText::new(message).size(theme::TEXT_SMALL).color(color));
    }
    if !state.export.open {
        return;
    }
    ui.add_space(theme::SP1);
    let before = state.export.style;
    ui.radio_value(
        &mut state.export.style,
        ExportStyle::Story,
        "Story (indented)",
    )
    .on_hover_text("Indented paragraphs, back and forth, like a book");
    ui.radio_value(&mut state.export.style, ExportStyle::Labeled, "AI: / Name:")
        .on_hover_text("Each turn starts with AI: or your name");
    ui.label(theme::muted(ui, "Uses your name from the right panel."));
    if before != state.export.style {
        state.save_export_prefs();
    }
    let blocked = state.export_blocked();
    ui.horizontal(|ui| {
        let save = ui
            .add_enabled(blocked.is_none(), Button::new("Save file"))
            .on_disabled_hover_text(blocked.unwrap_or_default());
        if save.clicked() {
            state.export_to_file();
        }
        let json = ui
            .add_enabled(blocked.is_none(), Button::new("Save .json"))
            .on_hover_text("The whole chat, so Import can bring it back")
            .on_disabled_hover_text(blocked.unwrap_or_default());
        if json.clicked() {
            state.export_json_to_file();
        }
        let copy = ui
            .add_enabled(blocked.is_none(), Button::new("Copy"))
            .on_hover_text("Copy the export to the clipboard")
            .on_disabled_hover_text(blocked.unwrap_or_default());
        if copy.clicked() {
            let text = state.export_text();
            ui.ctx().copy_text(text);
            state.export.message = Some("Copied to the clipboard.".into());
        }
    });
    if let Some(message) = &state.export.message {
        let color = theme::colors(ui).muted;
        ui.label(RichText::new(message).size(theme::TEXT_SMALL).color(color));
    }
}
