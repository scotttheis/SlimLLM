//! The `.MD` button, the Assistant button with its Rename link, and the title of a tool call
//! that touches the computer or an app.

use eframe::egui::{self, Button, RichText, Sense};
use serde_json::Value;
use slimllm_core::chat_tools::MAX_NAME_CHARS;

use crate::state::{Action, GuiState};
use crate::theme;

/// Longest command or path in a tool call's title.
const TITLE_CHARS: usize = 60;
/// Width kept for the Assistant button beside the Voice switch.
const COLUMN: f32 = 110.0;

pub(crate) fn md_button_id() -> egui::Id {
    egui::Id::unique("slimllm-md-button")
}

pub(crate) fn assistant_button_id() -> egui::Id {
    egui::Id::unique("slimllm-assistant-button")
}

pub(crate) fn rename_id() -> egui::Id {
    egui::Id::unique("slimllm-assistant-rename")
}

fn lit_button(ui: &mut egui::Ui, label: &str, lit: bool) -> egui::Response {
    let colors = theme::colors(ui);
    ui.add(if lit {
        Button::new(RichText::new(label).color(colors.accent_text)).fill(colors.accent)
    } else {
        Button::new(label)
    })
}

pub fn md_button(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let hover = match &state.switches.tools.agents_file {
        None => "Choose your agents file.".to_owned(),
        Some(path) if state.switches.md => format!(
            "ON: the AI reads {} before your next message. Click to turn off.",
            path.display()
        ),
        Some(path) => format!(
            "Off. Click to have the AI read {}. Change it under Tools.",
            path.display()
        ),
    };
    let button = lit_button(ui, ".MD", state.switches.md).on_hover_text(hover);
    ui.interact(button.rect, md_button_id(), Sense::hover());
    if button.clicked() {
        actions.extend(state.md_clicked());
    }
}

/// The Assistant button sits beside the Voice switch when there is one.
pub(crate) fn shares_voice_row(state: &GuiState) -> bool {
    #[cfg(feature = "voice")]
    {
        state.voice.available
    }
    #[cfg(not(feature = "voice"))]
    {
        let _ = state;
        false
    }
}

/// The button's place at the right of the Voice row.
#[cfg(feature = "voice")]
pub(crate) fn assistant_in_row(ui: &mut egui::Ui, state: &mut GuiState) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(COLUMN.min(ui.available_width()), 0.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| assistant_button(ui, state),
        );
    });
}

/// The full-access button, renamable with the link under it.
pub fn assistant_button(ui: &mut egui::Ui, state: &mut GuiState) {
    let name = state.switches.tools.assistant_label().to_owned();
    let lit = state.switches.assistant;
    let hover = if lit {
        format!(
            "{name} is ON: the AI reads, changes and deletes files, runs any command and uses \
             your apps without asking. Click to turn off."
        )
    } else {
        format!(
            "Give the AI FULL ACCESS to this computer: files, commands and apps, without asking. \
             It works in {}.",
            state.switches.work_dir.display()
        )
    };
    ui.vertical(|ui| {
        let button = lit_button(ui, &name, lit).on_hover_text(hover);
        ui.interact(button.rect, assistant_button_id(), Sense::hover());
        if button.clicked() {
            state.switches.assistant = !lit;
        }
        if let Some(text) = state.switches.renaming.as_mut() {
            let field = ui.add(
                egui::TextEdit::singleline(text)
                    .char_limit(MAX_NAME_CHARS)
                    .desired_width(COLUMN),
            );
            if field.lost_focus() {
                let keep = !ui.input(|i| i.key_pressed(egui::Key::Escape));
                state.finish_rename_assistant(keep);
            } else {
                field.request_focus();
            }
        } else {
            let link = ui.link(RichText::new("Rename").size(theme::TEXT_SMALL));
            ui.interact(link.rect, rename_id(), Sense::hover());
            if link.clicked() {
                state.switches.renaming = Some(name.clone());
            }
        }
    });
}

/// What a tool call did, in a few words: the command, the file, or the app and tool.
pub(crate) fn call_title(name: &str, arguments: &str) -> String {
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let title = match name {
        "computer__run" => text("command").map(|c| format!("Ran: {c}")),
        "computer__write_file" => text("path").map(|p| format!("Wrote file: {p}")),
        "computer__edit_file" => text("path").map(|p| format!("Edited file: {p}")),
        "computer__read_file" => text("path").map(|p| format!("Read file: {p}")),
        "computer__list_dir" => text("path").map(|p| format!("Listed folder: {p}")),
        "apps__list" => Some("Looked at your apps".to_owned()),
        "apps__find_tools" => text("app").map(|a| format!("Looked for tools in {a}")),
        "apps__describe_tool" => text("app")
            .zip(text("tool"))
            .map(|(a, t)| format!("Read how {a} {t} works")),
        "apps__use_tool" => text("app")
            .zip(text("tool"))
            .map(|(a, t)| format!("{a}__{t}")),
        _ => None,
    };
    let title = title.unwrap_or_else(|| name.to_owned());
    let mut line: String = title.lines().next().unwrap_or_default().to_owned();
    if line.chars().count() > TITLE_CHARS {
        line = line.chars().take(TITLE_CHARS).collect();
        line.push('\u{2026}');
    } else if line != title {
        line.push('\u{2026}');
    }
    line
}

#[cfg(test)]
#[path = "view_switches_tests.rs"]
mod tests;
