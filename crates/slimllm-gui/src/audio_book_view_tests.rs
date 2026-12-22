use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use slimllm_audio::book::BookSettings;
use slimllm_audio::session::Session;

use super::{
    book_name_id, book_title_id, clear_lines_cancel_id, clear_lines_confirm_id,
    clear_lines_modal_id, drop_hint_id, open_id, paste_text_id,
};
use crate::audio_book::BookAction;
use crate::state::{Action, GuiState, Tool};
use crate::view::tests::{frame, pointer, sized};

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

fn state() -> GuiState {
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.select_tool(Tool::Audio);
    state
}

fn book_state() -> GuiState {
    let mut state = state();
    state.audio.book.install_session(
        Session::from_text("Sample", "One. Two. Three.", BookSettings::default(), None).unwrap(),
    );
    state
}

fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) -> Vec<Action> {
    for _ in 0..2 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(id)
        .expect("button is drawn")
        .rect
        .center();
    frame(ctx, state, pointer(at, None));
    frame(ctx, state, pointer(at, Some(true)));
    let actions = frame(ctx, state, pointer(at, Some(false)));
    frame(ctx, state, pointer(at, None));
    actions
}

#[test]
fn book_controls_show_the_name_and_open_or_paste_actions() {
    let ctx = egui::Context::default();
    let mut state = book_state();
    frame(&ctx, &mut state, sized(1200.0, 800.0));

    assert!(ctx.read_response(open_id()).is_some());
    assert!(ctx.read_response(paste_text_id()).is_some());
    assert!(ctx.read_response(book_name_id()).is_some());
    assert!(ctx.read_response(book_title_id()).is_some());

    let open = click(&ctx, &mut state, open_id());
    assert!(matches!(
        open.as_slice(),
        [Action::AudioBook(BookAction::OpenDialog)]
    ));
    assert!(state.audio.book.importing);
    state.audio.book.cancel_import();
    let paste = click(&ctx, &mut state, paste_text_id());
    assert!(matches!(
        paste.as_slice(),
        [Action::AudioBook(BookAction::PasteClipboard)]
    ));
}

#[test]
fn empty_book_and_hovered_file_show_the_drop_zone_hint() {
    let ctx = egui::Context::default();
    let mut state = state();
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(drop_hint_id()).is_some());

    let mut input = sized(1200.0, 800.0);
    input.hovered_files.push(egui::HoveredFile {
        path: Some(PathBuf::from("incoming.txt")),
        mime: "text/plain".into(),
    });
    frame(&ctx, &mut state, input);
    assert!(ctx.read_response(drop_hint_id()).is_some());

    state.audio.book.install_session(
        Session::from_text("Sample", "A row.", BookSettings::default(), None).unwrap(),
    );
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    let mut input = sized(1200.0, 800.0);
    input.hovered_files.push(egui::HoveredFile {
        path: Some(PathBuf::from("incoming.epub")),
        mime: "application/epub+zip".into(),
    });
    frame(&ctx, &mut state, input);
    assert!(ctx.read_response(drop_hint_id()).is_some());
}

#[test]
fn dropping_a_file_returns_the_same_import_action_used_by_open() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Dropped.txt");
    std::fs::write(&path, "Dropped line.").unwrap();
    let ctx = egui::Context::default();
    let mut state = state();
    let mut input = sized(1200.0, 800.0);
    input.dropped_files.push(Arc::new(Dropped(path.clone())));

    let actions = frame(&ctx, &mut state, input);

    assert!(matches!(
        actions.as_slice(),
        [Action::AudioBook(BookAction::ImportPath(dropped))] if dropped == &path
    ));
    assert!(state.audio.book.importing);
}

#[test]
fn dropped_epub_and_unsupported_files_both_reach_the_import_validator() {
    let temp = tempfile::tempdir().unwrap();
    for name in ["Dropped.epub", "notes.pdf"] {
        let path = temp.path().join(name);
        std::fs::write(&path, b"fixture").unwrap();
        let ctx = egui::Context::default();
        let mut state = state();
        let mut input = sized(1200.0, 800.0);
        input.dropped_files.push(Arc::new(Dropped(path.clone())));

        let actions = frame(&ctx, &mut state, input);

        assert!(matches!(
            actions.as_slice(),
            [Action::AudioBook(BookAction::ImportPath(dropped))] if dropped == &path
        ));
        assert!(state.audio.book.importing);
    }
}

#[test]
fn clear_lines_button_opens_a_confirmation_modal_that_can_be_cancelled() {
    let ctx = egui::Context::default();
    let mut state = book_state();
    click(&ctx, &mut state, crate::audio_book_table::clear_lines_id());

    assert!(state.audio.book.clear_lines_confirmation);
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(clear_lines_modal_id()).is_some());
    assert!(ctx.read_response(clear_lines_confirm_id()).is_some());
    assert!(ctx.read_response(clear_lines_cancel_id()).is_some());

    click(&ctx, &mut state, clear_lines_cancel_id());
    assert!(!state.audio.book.clear_lines_confirmation);
    assert_eq!(state.audio.book.book_name(), Some("Sample"));
    assert_eq!(state.audio.book.rows.len(), 3);
}

#[test]
fn confirming_clear_lines_drops_the_working_book() {
    let ctx = egui::Context::default();
    let mut state = book_state();
    click(&ctx, &mut state, crate::audio_book_table::clear_lines_id());
    click(&ctx, &mut state, clear_lines_confirm_id());

    assert!(state.audio.book.session.is_none());
    assert!(state.audio.book.rows.is_empty());
}
