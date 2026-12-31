//! The `.MD` button ("Agents.md" in the Assistant tab), the "Access" button, the name, and the title of a
//! tool call that touches the computer or an app.

use eframe::egui::{self, Button, RichText, Sense};
use serde_json::Value;
use slimllm_core::chat_tools::MAX_NAME_CHARS;

use crate::state::{Action, GuiState};
use crate::theme;

/// Longest command or path in a tool call's title.
const TITLE_CHARS: usize = 60;

pub(crate) fn md_button_id() -> egui::Id {
    egui::Id::unique("slimllm-md-button")
}

pub(crate) fn assistant_button_id() -> egui::Id {
    egui::Id::unique("slimllm-assistant-button")
}

pub(crate) fn name_id() -> egui::Id {
    egui::Id::unique("slimllm-assistant-name")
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
    let button = lit_button(ui, state.md_label(), state.switches.md).on_hover_text(hover);
    ui.interact(button.rect, md_button_id(), Sense::hover());
    if button.clicked() {
        actions.extend(state.md_clicked());
    }
}

/// The full-access button, "Access"; blue while on, like Internet and Agents.md.
pub fn assistant_button(ui: &mut egui::Ui, state: &mut GuiState) {
    if state.anonymous {
        let off = ui.add_enabled(false, Button::new("Access"));
        off.on_disabled_hover_text(crate::anonymous::NO_ACCESS);
        return;
    }
    let lit = state.switches.assistant;
    let hover = if lit {
        "Access is ON for messages sent from this tab: the AI reads, changes and \
             deletes files, runs any command and uses your apps without asking. Click to turn off."
            .to_owned()
    } else {
        format!(
            "Off. Click to give the AI FULL ACCESS to this computer: files, commands and apps, \
             without asking. Only messages sent from this tab have it. \
             It works in {}.",
            state.switches.work_dir.display()
        )
    };
    let button = lit_button(ui, "Access", lit).on_hover_text(hover);
    ui.interact(button.rect, assistant_button_id(), Sense::hover());
    if button.clicked() {
        state.switches.assistant = !lit;
    }
}

/// The Assistant's name. Saved when the field is left.
pub fn assistant_name(ui: &mut egui::Ui, state: &mut GuiState) {
    ui.label("Name");
    let saved = state.switches.tools.assistant_label().to_owned();
    let mut text = state.switches.renaming.clone().unwrap_or(saved);
    let field = ui
        .add(
            egui::TextEdit::singleline(&mut text)
                .char_limit(MAX_NAME_CHARS)
                .hint_text("Assistant")
                .desired_width(f32::INFINITY),
        )
        .on_hover_text("What the assistant is called.");
    ui.interact(field.rect, name_id(), Sense::hover());
    if field.changed() {
        state.switches.renaming = Some(text);
    }
    if field.lost_focus() {
        let keep = !ui.input(|i| i.key_pressed(egui::Key::Escape));
        state.finish_rename_assistant(keep);
    }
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
        "avatar_list" => Some("Looked at what the avatar can do".to_owned()),
        "avatar_pose" => Some("Posed the avatar".to_owned()),
        "avatar_motion" => Some(match text("play") {
            Some(motion) => format!("Moved the avatar: {motion}"),
            None => "Moved the avatar".to_owned(),
        }),
        "avatar_look" => Some("Changed the avatar's look".to_owned()),
        "avatar_outfit" => Some(match text("outfit") {
            Some(outfit) => format!("Changed into: {outfit}"),
            None => "Looked in the closet".to_owned(),
        }),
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
