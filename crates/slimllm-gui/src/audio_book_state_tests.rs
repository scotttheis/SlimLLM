use slimllm_audio::book::{BookSettings, LineStatus};
use slimllm_audio::session::Session;

use super::super::AudioBookState;

fn state() -> AudioBookState {
    let session = Session::from_text(
        "Shared Book",
        "First line. Second line.",
        BookSettings::default(),
        Some("alice".into()),
    )
    .expect("sample session");
    let mut state = AudioBookState::default();
    state.install_session(session);
    state
}

#[test]
fn worker_changes_the_shared_session_and_the_book_rows_refresh_from_it() {
    let mut state = state();
    let shared = state.session_handle().expect("open session");
    let mut session = shared.lock().expect("session lock");
    let path = session.audio_path("1").expect("audio path");
    std::fs::write(path, b"sample audio").expect("sample output");
    session
        .record_line_done("1", Some("alice".into()), "fake".into(), 1.0)
        .expect("record output");
    drop(session);

    state.refresh_worker_line("1");

    assert_eq!(state.rows[0].status, LineStatus::Done);
}

#[test]
fn pause_sliders_clamp_and_survive_save_and_open() {
    let mut state = state();
    state
        .set_pause_gaps_seconds(7.0, -1.0)
        .expect("set pause values");
    assert_eq!(state.pause_line_seconds, 5.0);
    assert_eq!(state.pause_sentence_seconds, 0.0);

    let temp = tempfile::tempdir().expect("temporary folder");
    let saved = temp.path().join("Saved book");
    let shared = state.session_handle().expect("open session");
    shared
        .lock()
        .expect("session lock")
        .save_to(&saved)
        .expect("save book");
    let reopened = Session::open(&saved).expect("reopen book");
    assert_eq!(reopened.book().settings.pause_line_ms, 5_000);
    assert_eq!(reopened.book().settings.pause_sentence_ms, 0);
}
