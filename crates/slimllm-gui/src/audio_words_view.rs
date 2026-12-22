//! Word Replacer window for ordered rules and saved rule lists.

use eframe::egui::{self, Button, RichText, Sense, TextEdit};

use crate::audio_words::{AudioWordsState, WordAction};
use crate::theme;

pub(crate) fn window_id() -> egui::Id {
    egui::Id::unique("audio-word-replacer-window")
}

pub(crate) fn rule_find_id(index: usize) -> egui::Id {
    egui::Id::unique(("audio-word-rule-find", index))
}

pub(crate) fn rule_replace_id(index: usize) -> egui::Id {
    egui::Id::unique(("audio-word-rule-replace", index))
}

pub(crate) fn apply_id() -> egui::Id {
    egui::Id::unique("audio-word-replacer-apply")
}

fn list_combo_id() -> egui::Id {
    egui::Id::unique("audio-word-list-combo")
}

fn list_name_id() -> egui::Id {
    egui::Id::unique("audio-word-list-name")
}

fn add_rule_id() -> egui::Id {
    egui::Id::unique("audio-word-rule-add")
}

fn save_list_id() -> egui::Id {
    egui::Id::unique("audio-word-list-save")
}

fn load_list_id() -> egui::Id {
    egui::Id::unique("audio-word-list-load")
}

/// Draw the reusable window; the caller owns busy-state checks and routes emitted actions.
pub(crate) fn window(
    ctx: &egui::Context,
    state: &mut AudioWordsState,
    generating_or_paused: bool,
    open_blocked: bool,
    apply_blocked: bool,
    actions: &mut Vec<WordAction>,
) {
    if !state.open {
        return;
    }
    let guard_message = if generating_or_paused {
        Some("Stop generation first")
    } else if open_blocked || apply_blocked {
        Some("Wait for export to finish")
    } else {
        None
    };
    if let Some(message) = guard_message {
        state.message = Some(message.into());
    }
    let disabled = guard_message.is_some();
    let mut open = state.open;
    crate::view_dialog::window(
        ctx,
        "Word Replacer",
        &mut open,
        |window| window.id(window_id()).resizable(true).default_width(600.0),
        |ui| {
            if let Some(message) = guard_message {
                ui.label(theme::muted(ui, message));
            }
            saved_lists(ui, state, actions, disabled, guard_message);
            ui.separator();
            ui.label("Rules run from top to bottom.");
            let mut remove = None;
            ui.add_enabled_ui(!disabled, |ui| {
                for (index, rule) in state.rules.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let find = ui.add(TextEdit::singleline(&mut rule.find).hint_text("Find"));
                        ui.interact(find.rect, rule_find_id(index), Sense::hover());
                        ui.label("->");
                        let replacement =
                            ui.add(TextEdit::singleline(&mut rule.replace).hint_text("Replace"));
                        ui.interact(replacement.rect, rule_replace_id(index), Sense::hover());
                        ui.checkbox(&mut rule.whole_word, "Whole word");
                        ui.checkbox(&mut rule.match_case, "Match case");
                        if ui.small_button("×").clicked() {
                            remove = Some(index);
                        }
                    });
                }
                let add = ui.button("Add rule");
                ui.interact(add.rect, add_rule_id(), Sense::hover());
                if add.clicked() {
                    state.rules.push(empty_rule());
                }
            });
            if let Some(index) = remove
                && index < state.rules.len()
            {
                state.rules.remove(index);
            }
            ui.separator();
            ui.horizontal(|ui| {
                let apply = ui
                    .add_enabled(!disabled, theme::primary_button(ui, "Apply"))
                    .on_disabled_hover_text(guard_message.map_or("", |message| message));
                ui.interact(apply.rect, apply_id(), Sense::hover());
                if apply.clicked()
                    && let Some(action) = state.request_apply(guard_message)
                {
                    actions.push(action);
                }
                if let Some(message) = &state.message {
                    ui.label(RichText::new(message).color(theme::colors(ui).muted));
                }
            });
        },
    );
    state.open = open;
}

fn saved_lists(
    ui: &mut egui::Ui,
    state: &mut AudioWordsState,
    actions: &mut Vec<WordAction>,
    disabled: bool,
    guard_message: Option<&str>,
) {
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(list_combo_id())
            .selected_text(
                state
                    .selected_list
                    .as_deref()
                    .map_or("Saved word lists", |name| name),
            )
            .show_ui(ui, |ui| {
                for name in &state.list_names {
                    ui.selectable_value(&mut state.selected_list, Some(name.clone()), name);
                }
            });
        let load = ui
            .add_enabled(
                !disabled && state.selected_list.is_some(),
                Button::new("Load"),
            )
            .on_disabled_hover_text(
                guard_message.map_or("Choose a saved list first", |message| message),
            );
        ui.interact(load.rect, load_list_id(), Sense::hover());
        if load.clicked()
            && let Some(action) = state.request_load_selected(guard_message)
        {
            actions.push(action);
        }
        let name = ui.add(
            TextEdit::singleline(&mut state.list_name)
                .hint_text("List name")
                .desired_width(130.0),
        );
        ui.interact(name.rect, list_name_id(), Sense::hover());
        let save = ui
            .add_enabled(!disabled, Button::new("Save list"))
            .on_disabled_hover_text(guard_message.map_or("", |message| message));
        ui.interact(save.rect, save_list_id(), Sense::hover());
        if save.clicked()
            && let Some(action) = state.request_save(guard_message)
        {
            actions.push(action);
        }
    });
}

fn empty_rule() -> slimllm_audio::words::WordRule {
    slimllm_audio::words::WordRule {
        find: String::new(),
        replace: String::new(),
        whole_word: false,
        match_case: false,
    }
}

#[cfg(test)]
#[path = "audio_words_view_tests.rs"]
mod tests;
