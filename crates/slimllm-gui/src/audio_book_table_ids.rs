//! Stable widget identities for the Audio book table.

use eframe::egui;

pub(crate) fn scroll_area_id() -> egui::Id {
    egui::Id::unique("audio-book-table-scroll")
}

pub(crate) fn row_surface_id(line_id: &str) -> egui::Id {
    egui::Id::unique(("audio-book-row-surface", line_id))
}

pub(crate) fn line_number_id(line_id: &str) -> egui::Id {
    egui::Id::unique(("audio-book-line-number", line_id))
}

pub(crate) fn text_edit_id(line_id: &str) -> egui::Id {
    egui::Id::unique(("audio-book-text", line_id))
}

pub(crate) fn narrator_dropdown_id(line_id: &str) -> egui::Id {
    egui::Id::unique(("audio-book-narrator", line_id))
}

pub(crate) fn narrator_option_id(line_id: &str, name: &str) -> egui::Id {
    egui::Id::unique(("audio-book-narrator-option", line_id, name))
}

pub(crate) fn status_id(line_id: &str) -> egui::Id {
    egui::Id::unique(("audio-book-status", line_id))
}

/// The spinner on the row being generated now.
pub(crate) fn generating_spinner_id(line_id: &str) -> egui::Id {
    egui::Id::unique(("audio-book-generating", line_id))
}

pub(crate) fn regen_id(line_id: &str) -> egui::Id {
    egui::Id::unique(("audio-book-regen", line_id))
}

pub(crate) fn select_all_id() -> egui::Id {
    egui::Id::unique("audio-book-select-all")
}

pub(crate) fn clear_lines_id() -> egui::Id {
    egui::Id::unique("audio-book-clear-lines")
}

pub(crate) fn clear_narrator_id() -> egui::Id {
    egui::Id::unique("audio-book-clear-narrator")
}

pub(crate) fn clear_generated_id() -> egui::Id {
    egui::Id::unique("audio-book-clear-generated")
}

#[cfg(test)]
#[path = "audio_book_table_ids_tests.rs"]
mod tests;
