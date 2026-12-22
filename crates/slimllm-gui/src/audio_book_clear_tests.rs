use std::fs;

use slimllm_audio::book::{BookSettings, LineStatus};
use slimllm_audio::session::Session;

use crate::audio_book::AudioBookState;

fn generated_state() -> AudioBookState {
    let mut session = Session::from_text(
        "Clear me",
        "Done. Stale. Failed. Plain.",
        BookSettings::default(),
        Some("Reader".into()),
    )
    .unwrap();
    for id in ["1", "2", "3"] {
        fs::write(session.audio_path(id).unwrap(), b"fake wav").unwrap();
        session
            .record_line_done(id, Some("Reader".into()), "FakeEngine".into(), 1.0)
            .unwrap();
    }
    session.edit_line_text("2", "Stale.").unwrap();
    session.record_line_failure("3", "failed").unwrap();
    let mut state = AudioBookState::default();
    state.install_session(session);
    state
}

#[test]
fn clear_lines_cancel_keeps_the_book_and_confirm_drops_the_session() {
    let mut state = generated_state();
    let rows = state.rows.clone();
    let version = state.row_version;

    state.request_clear_lines();
    assert!(state.clear_lines_confirmation);
    state.cancel_clear_lines();
    assert!(!state.clear_lines_confirmation);
    assert!(state.session.is_some());
    assert_eq!(state.rows, rows);
    assert_eq!(state.row_version, version);

    state.request_clear_lines();
    state.confirm_clear_lines();
    assert!(state.session.is_none());
    assert!(state.rows.is_empty());
    assert!(state.selection.is_empty());
    assert_eq!(state.row_version, version + 1);
}

#[test]
fn clear_narrator_restores_recorded_audio_voice_and_defaults_other_rows() {
    let mut state = generated_state();
    state
        .pick_narrator("1", Some("Different reader".into()))
        .unwrap();
    state.clear_narrators().unwrap();

    assert_eq!(state.rows[0].narrator.as_deref(), Some("Reader"));
    assert_eq!(state.rows[0].status, LineStatus::Stale);
    assert_eq!(state.rows[3].narrator, None);
}

#[test]
fn clear_generated_is_refused_while_generating_and_clears_rows_when_idle() {
    let mut state = generated_state();
    let working_dir = state
        .session_handle()
        .and_then(|session| {
            session
                .lock()
                .ok()
                .map(|session| session.working_dir().to_path_buf())
        })
        .expect("session working directory");
    let version = state.row_version;

    assert_eq!(
        state.clear_generated(true).unwrap_err(),
        "Stop generation first"
    );
    assert_eq!(state.rows[0].status, LineStatus::Done);
    assert!(working_dir.join("audio/1.wav").is_file());
    assert_eq!(state.row_version, version);

    assert_eq!(state.clear_generated(false).unwrap(), 3);
    assert!(
        state.rows[..3]
            .iter()
            .all(|row| row.status == LineStatus::None)
    );
    assert!(state.rows[3].status == LineStatus::None);
    assert!((1..=3).all(|number| !working_dir.join(format!("audio/{number}.wav")).exists()));
    assert_eq!(state.row_version, version + 1);
}
