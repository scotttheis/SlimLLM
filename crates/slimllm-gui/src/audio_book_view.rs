//! Controls around the Audio book table: import, title and drop target.

use eframe::egui::{self, Align2, Color32, Sense};

use crate::audio_book::BookAction;
use crate::state::{Action, GuiState};
use crate::theme;

const DROP_HINT: &str = "Drop a .txt or .epub file here to open it";

pub(crate) fn open_id() -> egui::Id {
    egui::Id::unique("audio-book-open")
}

pub(crate) fn paste_text_id() -> egui::Id {
    egui::Id::unique("audio-book-paste-text")
}

pub(crate) fn book_name_id() -> egui::Id {
    egui::Id::unique("audio-book-name")
}

pub(crate) fn book_title_id() -> egui::Id {
    egui::Id::unique("audio-book-title")
}

pub(crate) fn drop_hint_id() -> egui::Id {
    egui::Id::unique("audio-book-drop-hint")
}

pub(crate) fn clear_lines_modal_id() -> egui::Id {
    egui::Id::unique("audio-book-clear-lines-modal")
}

pub(crate) fn clear_lines_confirm_id() -> egui::Id {
    egui::Id::unique("audio-book-clear-lines-confirm")
}

pub(crate) fn clear_lines_cancel_id() -> egui::Id {
    egui::Id::unique("audio-book-clear-lines-cancel")
}

pub fn show(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let hovering_file = ui.input(|input| !input.raw.hovered_files.is_empty());
    let dropped_path = ui.input(|input| {
        input
            .raw
            .dropped_files
            .first()
            .map(|file| file.path().to_path_buf())
    });
    if let Some(path) = dropped_path
        && !state.audio.book.importing
    {
        if path.as_os_str().is_empty() {
            state.audio.book.message = Some("Only .txt and .epub files can be opened.".into());
        } else {
            actions.push(
                state
                    .audio
                    .book
                    .request_import(BookAction::ImportPath(path)),
            );
        }
    }

    if let Some(name) = state.audio.book.book_name() {
        let title = format!("{name}: {} lines", state.audio.book.rows.len());
        let response = ui.label(crate::theme::title(title));
        ui.interact(response.rect, book_title_id(), Sense::hover());
    }
    if let Some(message) = state.audio.book.message.as_deref() {
        ui.label(message);
    }

    let has_book = state.audio.book.session.is_some();
    if hovering_file || !has_book {
        draw_drop_hint(ui, has_book);
    }
    if has_book {
        crate::audio_book_table::show(ui, state, actions);
    }
}

fn draw_drop_hint(ui: &mut egui::Ui, has_book: bool) {
    let height = if has_book {
        40.0
    } else {
        ui.available_height().max(80.0)
    };
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(rect, 6.0, theme::colors(ui).hover);
    ui.painter().rect_stroke(
        rect,
        6.0,
        egui::Stroke::new(1.0, theme::colors(ui).border),
        egui::StrokeKind::Inside,
    );
    let response = ui.interact(rect, drop_hint_id(), Sense::hover());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        DROP_HINT,
        egui::TextStyle::Button.resolve(ui.style()),
        Color32::from_rgb(128, 132, 142),
    );
    let _ = response;
}

pub fn clear_lines_modal(ctx: &egui::Context, state: &mut GuiState) {
    if !state.audio.book.clear_lines_confirmation {
        return;
    }
    let mut choice = None;
    let response = crate::view_dialog::modal(ctx, clear_lines_modal_id()).show(ctx, |ui| {
        ui.set_max_width(420.0);
        let heading = crate::view_dialog::heading(ui, "Clear Lines?");
        ui.interact(heading.rect, clear_lines_modal_id(), Sense::hover());
        ui.label("This removes the current working book and its lines.");
        use crate::view_dialog::Kind;
        let clicked = crate::view_dialog::buttons(
            ui,
            &[("Cancel", Kind::Plain), ("Clear Lines", Kind::Danger)],
        );
        let (cancel, confirm) = (&clicked[0], &clicked[1]);
        ui.interact(confirm.rect, clear_lines_confirm_id(), Sense::hover());
        if confirm.clicked() {
            choice = Some(true);
        }
        ui.interact(cancel.rect, clear_lines_cancel_id(), Sense::hover());
        if cancel.clicked() {
            choice = Some(false);
        }
    });
    match choice {
        Some(true) => state.audio.confirm_clear_lines(),
        Some(false) => state.audio.book.cancel_clear_lines(),
        None if response.should_close() => state.audio.book.cancel_clear_lines(),
        None => {}
    }
}

#[cfg(test)]
#[path = "audio_book_view_tests.rs"]
mod tests;
