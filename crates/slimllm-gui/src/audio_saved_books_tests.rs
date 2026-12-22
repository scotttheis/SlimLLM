use std::sync::{Arc, Mutex};

use slimllm_audio::book::{BookSettings, load_book};
use slimllm_audio::session::Session;
use slimllm_audio::worker::GenState;
use slimllm_core::audio_config::AudioConfig;

use super::{
    AudioSavedBooksState, SavedBookAction, SavedBookReply, open_saved_session, save_locked_session,
    save_session,
};
use crate::audio_gen::{AudioGenState, ExportState};
use crate::audio_state::AudioAction;
use crate::state::Action;

fn session(name: &str, source: &str) -> Session {
    Session::from_text(name, source, BookSettings::default(), None).expect("session is valid")
}

#[test]
fn save_uses_the_default_audio_books_folder() {
    let data_dir = tempfile::tempdir().expect("tempdir is available");
    let session = session("My Book", "The first line.");
    let saved =
        save_session(&session, data_dir.path(), &AudioConfig::default()).expect("book saves");

    assert_eq!(saved, data_dir.path().join("audio/books/My Book"));
    assert_eq!(
        load_book(&saved).expect("saved manifest loads").name,
        "My Book"
    );
}

#[test]
fn saved_book_is_unchanged_until_the_working_copy_is_saved_again() {
    let data_dir = tempfile::tempdir().expect("tempdir is available");
    let original = session("Copy", "Original sentence.");
    let saved =
        save_session(&original, data_dir.path(), &AudioConfig::default()).expect("book saves");
    let mut working = open_saved_session(&saved.join("book.json")).expect("book opens");
    assert_ne!(working.working_dir(), saved.as_path());

    working
        .edit_line_text("1", "Edited sentence.")
        .expect("working copy edits");
    assert_eq!(
        load_book(&saved)
            .expect("saved source remains readable")
            .lines[0]
            .text,
        "Original sentence."
    );

    assert_eq!(
        save_session(&working, data_dir.path(), &AudioConfig::default()).expect("book saves"),
        saved
    );
    assert_eq!(
        load_book(&saved).expect("saved source reloads").lines[0].text,
        "Edited sentence."
    );
}

#[test]
fn importing_a_session_with_a_saved_name_never_changes_the_saved_book() {
    let data_dir = tempfile::tempdir().expect("tempdir is available");
    let original = session("Story", "Saved text.");
    let saved =
        save_session(&original, data_dir.path(), &AudioConfig::default()).expect("book saves");
    let mut imported = session("Story", "Imported text.");
    imported
        .edit_line_text("1", "Changed imported text.")
        .expect("imported session edits");

    assert_eq!(
        load_book(&saved).expect("saved book still loads").lines[0].text,
        "Saved text."
    );
}

#[test]
fn locked_save_and_state_messages_report_the_outcome() {
    let data_dir = tempfile::tempdir().expect("tempdir is available");
    let config = AudioConfig::default();
    let session = Arc::new(Mutex::new(session("Locked", "Line.")));
    let path = save_locked_session(&session, data_dir.path(), &config).expect("locked save");
    let mut state = AudioSavedBooksState::default();

    assert_eq!(
        state.ctrl_s_pressed(true, true, true, None),
        Some(SavedBookAction::Save)
    );
    state.on_reply(SavedBookReply::Saved(Ok(path.clone())));

    assert_eq!(
        state.message.as_deref(),
        Some(format!("Saved book to {}.", path.display()).as_str())
    );
    assert!(!state.busy);
}

#[test]
fn open_action_and_open_reply_have_headless_path_support() {
    let data_dir = tempfile::tempdir().expect("tempdir is available");
    let original = session("Open", "Original.");
    let saved =
        save_session(&original, data_dir.path(), &AudioConfig::default()).expect("book saves");
    let mut state = AudioSavedBooksState::default();

    assert_eq!(
        state.request_open_path(saved.join("book.json"), None),
        Some(SavedBookAction::OpenPath(saved.join("book.json")))
    );
    let working = open_saved_session(&saved).expect("folder path opens");
    let name = working.book().name.clone();
    state.on_reply(SavedBookReply::Opened(Ok(working)));

    assert_eq!(
        state.message.as_deref(),
        Some(format!("Opened '{name}'.").as_str())
    );
    assert!(!state.busy);
}

#[test]
fn selected_path_completes_an_open_dialog_without_a_native_picker() {
    let mut state = AudioSavedBooksState::default();

    assert_eq!(
        state.request_open_dialog(None),
        Some(SavedBookAction::OpenDialog)
    );
    assert_eq!(
        state.request_open_path("chosen/book.json".into(), None),
        Some(SavedBookAction::OpenPath("chosen/book.json".into()))
    );
    assert!(state.busy);
}

#[test]
fn control_shortcut_and_busy_guards_are_state_only() {
    let mut state = AudioSavedBooksState::default();

    assert!(state.ctrl_s_pressed(false, true, true, None).is_none());
    assert!(state.ctrl_s_pressed(true, true, false, None).is_none());
    assert_eq!(state.message.as_deref(), Some("Open a book first."));
    assert!(
        state
            .request_open_dialog(Some("Stop generation first"))
            .is_none()
    );
    assert_eq!(state.message.as_deref(), Some("Stop generation first"));
    assert!(!state.busy);
}

#[test]
fn cancelled_open_clears_busy_state_with_a_message() {
    let mut state = AudioSavedBooksState::default();
    assert!(state.request_open_dialog(None).is_some());
    assert!(state.busy);
    state.on_reply(SavedBookReply::Cancelled);

    assert!(!state.busy);
    assert_eq!(state.message.as_deref(), Some("Open cancelled."));
}

#[test]
fn audio_state_routes_ctrl_s_and_blocks_open_during_generation_and_export() {
    let mut gui = crate::view::tests::state();
    gui.audio.book.install_session(session("Shortcut", "Line."));

    assert!(matches!(
        gui.audio.handle_save_shortcut(true, true),
        Some(Action::Audio(AudioAction::SavedBook(SavedBookAction::Save)))
    ));
    gui.audio.busy = false;
    gui.audio.saved_books.busy = false;
    gui.audio.generating = true;
    gui.audio.generation.phase = GenState::Paused;

    assert!(
        gui.audio
            .request_open_saved_path("saved/book.json".into())
            .is_none()
    );
    assert_eq!(
        gui.audio.saved_books.message.as_deref(),
        Some("Stop generation first")
    );
    assert!(!gui.audio.saved_books.busy);

    gui.audio.generating = false;
    gui.audio.generation = AudioGenState {
        export_state: ExportState::Exporting,
        ..Default::default()
    };
    assert!(gui.audio.request_open_saved_dialog().is_none());
    assert_eq!(
        gui.audio.saved_books.message.as_deref(),
        Some("Wait for export to finish")
    );
}
