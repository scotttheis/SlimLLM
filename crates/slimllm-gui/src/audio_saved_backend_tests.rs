use std::sync::{Arc, Mutex};

use slimllm_audio::book::{BookSettings, load_book};
use slimllm_audio::session::Session;
use slimllm_core::audio_config::AudioConfig;

use super::perform;
use crate::audio_saved_books::{SavedBookAction, SavedBookReply};

#[test]
fn backend_save_and_open_preserve_the_saved_book_until_the_next_save() {
    let data_dir = tempfile::tempdir().unwrap();
    let config = AudioConfig::default();
    let session = Session::from_text(
        "Working Copy",
        "Original text.",
        BookSettings::default(),
        None,
    )
    .unwrap();
    let session = Arc::new(Mutex::new(session));
    let saved = match perform(
        SavedBookAction::Save,
        Some(Arc::clone(&session)),
        data_dir.path().to_path_buf(),
        config.clone(),
    ) {
        SavedBookReply::Saved(Ok(path)) => path,
        _ => panic!("the background save should return its folder"),
    };

    session
        .lock()
        .unwrap()
        .edit_line_text("1", "Changed only in the working copy.")
        .unwrap();
    let opened = match perform(
        SavedBookAction::OpenPath(saved.join("book.json")),
        None,
        data_dir.path().to_path_buf(),
        config.clone(),
    ) {
        SavedBookReply::Opened(Ok(session)) => session,
        _ => panic!("the background open should return a private session"),
    };

    assert_ne!(opened.working_dir(), saved.as_path());
    assert_eq!(opened.book().lines[0].text, "Original text.");
    assert_eq!(load_book(&saved).unwrap().lines[0].text, "Original text.");

    let saved_again = perform(
        SavedBookAction::Save,
        Some(Arc::clone(&session)),
        data_dir.path().to_path_buf(),
        config,
    );
    assert!(matches!(saved_again, SavedBookReply::Saved(Ok(_))));
    assert_eq!(
        load_book(&saved).unwrap().lines[0].text,
        "Changed only in the working copy."
    );
}
