//! The right-click menu of the message boxes: spelling suggestions (when the click was on a
//! misspelled word), then Cut, Copy, Paste, Select all and Undo (user request 2026-12-11).

use eframe::egui::{
    self, ViewportCommand,
    text::{CCursor, CCursorRange},
    text_edit::{TextEditOutput, TextEditState},
};

use crate::theme;

/// One row of the menu.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Suggestion(String),
    NoSuggestions,
    AddToDictionary,
    Separator,
    Edit { action: EditAction, enabled: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditAction {
    Cut,
    Copy,
    Paste,
    SelectAll,
    Undo,
}

/// What the caller has to do: the spelling rows belong to the spell checker.
pub(crate) enum Spell {
    Replace(String),
    Add,
}

/// The rows to show. `suggestions` is `None` when the click was not on a misspelled word.
pub(crate) fn items(
    suggestions: Option<&[String]>,
    selected: bool,
    empty: bool,
    can_undo: bool,
) -> Vec<Item> {
    let mut rows = Vec::new();
    if let Some(suggestions) = suggestions {
        if suggestions.is_empty() {
            rows.push(Item::NoSuggestions);
        }
        rows.extend(suggestions.iter().cloned().map(Item::Suggestion));
        rows.extend([Item::Separator, Item::AddToDictionary, Item::Separator]);
    }
    rows.extend(
        [
            (EditAction::Cut, selected),
            (EditAction::Copy, selected),
            (EditAction::Paste, true),
            (EditAction::SelectAll, !empty),
            (EditAction::Undo, can_undo),
        ]
        .map(|(action, enabled)| Item::Edit { action, enabled }),
    );
    rows
}

/// Call after every `show` of a box with this menu. A right press moves egui's cursor and so
/// drops the selection; when the press is on the selection, put it back.
pub(crate) fn keep_selection(ui: &egui::Ui, output: &TextEditOutput) {
    let response = &output.response.response;
    let saved_id = response.id.with("menu-selection");
    let Some(mut state) = TextEditState::load(ui.ctx(), response.id) else {
        return;
    };
    let (right, pointer) = ui.input(|i| {
        let button = egui::PointerButton::Secondary;
        let right = i.pointer.button_down(button)
            || i.pointer.button_pressed(button)
            || i.pointer.button_released(button);
        (right, i.pointer.interact_pos())
    });
    if !right {
        let range = state.cursor.char_range();
        ui.data_mut(|d| d.insert_temp(saved_id, range));
        return;
    }
    let saved = ui.data(|d| d.get_temp::<Option<CCursorRange>>(saved_id));
    let (Some(Some(saved)), Some(pos)) = (saved, pointer) else {
        return;
    };
    let at = output.galley.cursor_from_pos(pos - output.galley_pos).index;
    let range = saved.as_sorted_char_range();
    if response.rect.contains(pos) && !saved.is_empty() && range.start <= at && at <= range.end {
        state.cursor.set_char_range(Some(saved));
        state.store(ui.ctx(), response.id);
        ui.ctx().request_repaint();
    }
}

/// The text as it was before the latest change, and egui's undo history moved back to it.
fn undone(state: &TextEditState, text: &str) -> Option<(CCursorRange, String, TextEditState)> {
    let mut undoer = state.undoer();
    let cursor = state
        .cursor
        .char_range()
        .unwrap_or_else(|| CCursorRange::one(CCursor::end_of_str(text)));
    let mut current = (cursor, text.to_owned());
    // Some undo points only move the cursor; go on until the text differs.
    while let Some(previous) = undoer.undo(&current).cloned() {
        if previous.1 != text {
            let mut state = state.clone();
            state.set_undoer(undoer);
            return Some((previous.0, previous.1, state));
        }
        if previous == current {
            break;
        }
        current = previous;
    }
    None
}

/// Puts the menu on a text box. Returns the spelling row that was clicked, and whether the
/// menu is open.
pub(crate) fn show(
    response: &egui::Response,
    text: &mut String,
    suggestions: Option<&[String]>,
) -> (Option<Spell>, bool) {
    let mut spell = None;
    let mut edit = None;
    let shown = response.context_menu(|ui| {
        let state = TextEditState::load(ui.ctx(), response.id).unwrap_or_default();
        let selected = state.cursor.char_range().is_some_and(|r| !r.is_empty());
        let can_undo = undone(&state, text).is_some();
        for item in items(suggestions, selected, text.is_empty(), can_undo) {
            match item {
                Item::Suggestion(word) => {
                    if ui.button(&word).clicked() {
                        spell = Some(Spell::Replace(word));
                        ui.close();
                    }
                }
                Item::NoSuggestions => {
                    ui.label(theme::muted(ui, "No suggestions"));
                }
                Item::AddToDictionary => {
                    if ui
                        .button("Add to dictionary")
                        .on_hover_text("Never mark this word again (saved in spelling_words.txt)")
                        .clicked()
                    {
                        spell = Some(Spell::Add);
                        ui.close();
                    }
                }
                Item::Separator => {
                    ui.separator();
                }
                Item::Edit { action, enabled } => {
                    let (label, keys) = match action {
                        EditAction::Cut => ("Cut", "Ctrl+X"),
                        EditAction::Copy => ("Copy", "Ctrl+C"),
                        EditAction::Paste => ("Paste", "Ctrl+V"),
                        EditAction::SelectAll => ("Select all", "Ctrl+A"),
                        EditAction::Undo => ("Undo", "Ctrl+Z"),
                    };
                    let button = egui::Button::new(label).shortcut_text(keys);
                    if ui.add_enabled(enabled, button).clicked() {
                        edit = Some(action);
                        ui.close();
                    }
                }
            }
        }
    });
    if let Some(action) = edit {
        apply(&response.ctx, response.id, text, action);
    }
    (spell, shown.is_some())
}

/// Does one of the edit rows on the box `id`.
fn apply(ctx: &egui::Context, id: egui::Id, text: &mut String, action: EditAction) {
    // The click in the menu took the focus; the box needs it for what follows.
    ctx.memory_mut(|m| m.request_focus(id));
    ctx.request_repaint();
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    // Cut, Copy and Paste go the way the keyboard shortcuts do: the window reads or writes
    // the system clipboard and hands the box the same event.
    match action {
        EditAction::Cut => ctx.send_viewport_cmd(ViewportCommand::RequestCut),
        EditAction::Copy => ctx.send_viewport_cmd(ViewportCommand::RequestCopy),
        EditAction::Paste => ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
        EditAction::SelectAll => {
            let all = CCursorRange::select_all_str(text);
            state.cursor.set_char_range(Some(all));
            state.store(ctx, id);
        }
        EditAction::Undo => {
            if let Some((cursor, previous, mut state)) = undone(&state, text) {
                *text = previous;
                state.cursor.set_char_range(Some(cursor));
                state.store(ctx, id);
            }
        }
    }
}

#[cfg(test)]
#[path = "edit_menu_tests.rs"]
mod tests;
