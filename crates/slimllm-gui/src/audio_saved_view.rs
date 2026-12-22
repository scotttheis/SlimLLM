//! The Tools menu: saved books and the Word Replacer.

use eframe::egui::{self, Button, Sense};

use crate::audio_saved_books::{AudioSavedBooksState, SavedBookAction};
use crate::audio_words::{AudioWordsState, WordAction};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ToolsGuards<'a> {
    pub save: Option<&'a str>,
    pub open: Option<&'a str>,
    pub words: Option<&'a str>,
}

pub(crate) fn word_replacer_id() -> egui::Id {
    egui::Id::unique("audio-tools-word-replacer")
}

pub(crate) fn save_book_id() -> egui::Id {
    egui::Id::unique("audio-tools-save-book")
}

pub(crate) fn open_saved_id() -> egui::Id {
    egui::Id::unique("audio-tools-open-saved-book")
}

/// The Tools dropdown's entries; returns requests for the Audio backend to perform.
pub(crate) fn tools_menu(
    ui: &mut egui::Ui,
    saved: &mut AudioSavedBooksState,
    words: &mut AudioWordsState,
    has_book: bool,
    guards: ToolsGuards<'_>,
    saved_actions: &mut Vec<SavedBookAction>,
    word_actions: &mut Vec<WordAction>,
) {
    const WAIT: &str = "Wait for the current Audio operation";
    let save_blocked = if !has_book {
        Some("Open a book first.")
    } else if saved.busy {
        Some(WAIT)
    } else {
        guards.save
    };
    if item(ui, "Save (Ctrl+S)", save_book_id(), save_blocked)
        && let Some(action) = saved.request_save(has_book, guards.save)
    {
        saved_actions.push(action);
    }
    let open_blocked = if saved.busy { Some(WAIT) } else { guards.open };
    if item(ui, "Open Saved Book…", open_saved_id(), open_blocked)
        && let Some(action) = saved.request_open_dialog(guards.open)
    {
        saved_actions.push(action);
    }
    ui.separator();
    let word_blocked = if saved.busy { Some(WAIT) } else { guards.words };
    if item(ui, "Word Replacer…", word_replacer_id(), word_blocked)
        && let Some(action) = words.request_open(guards.words)
    {
        word_actions.push(action);
    }
}

/// The last saved-book or Word Replacer note, shown in the top bar next to the menus.
pub(crate) fn tools_note<'a>(
    saved: &'a AudioSavedBooksState,
    words: &'a AudioWordsState,
) -> Option<&'a str> {
    saved.message.as_deref().or(words.message.as_deref())
}

/// A dropdown entry that closes the menu when clicked; `blocked` disables it and says why.
pub(crate) fn item(ui: &mut egui::Ui, label: &str, id: egui::Id, blocked: Option<&str>) -> bool {
    let response = ui
        .add_enabled(blocked.is_none(), Button::new(label).frame(false))
        .on_disabled_hover_text(blocked.unwrap_or_default());
    ui.interact(response.rect, id, Sense::hover());
    let clicked = response.clicked();
    if clicked {
        ui.close();
    }
    clicked
}

#[cfg(test)]
#[path = "audio_saved_view_tests.rs"]
mod tests;
