use std::fs;

use crate::book::{BookSettings, LineStatus};
use crate::session::Session;

#[test]
fn renaming_updates_assigned_and_recorded_narrator_names_without_staling_audio() {
    let mut session = done_session("Reader");

    assert_eq!(session.rename_narrator("Reader", "Renamed").unwrap(), 1);

    let line = &session.book().lines[0];
    assert_eq!(line.narrator.as_deref(), Some("Renamed"));
    assert_eq!(line.audio_narrator.as_deref(), Some("Renamed"));
    assert_eq!(line.status, LineStatus::Done);
}

#[test]
fn deleting_a_narrator_resets_its_lines_and_stales_done_audio() {
    let mut session = done_session("Reader");

    assert_eq!(session.delete_narrator("Reader").unwrap(), 1);

    let line = &session.book().lines[0];
    assert_eq!(line.narrator, None);
    assert_eq!(line.audio_narrator, None);
    assert_eq!(line.status, LineStatus::Stale);
}

#[test]
fn deleting_only_a_recorded_narrator_preserves_a_new_assignment() {
    let mut session = done_session("Reader");
    session
        .set_line_narrator("1", Some("Next narrator".into()))
        .unwrap();

    assert_eq!(session.delete_narrator("Reader").unwrap(), 1);

    let line = &session.book().lines[0];
    assert_eq!(line.narrator.as_deref(), Some("Next narrator"));
    assert_eq!(line.audio_narrator, None);
    assert_eq!(line.status, LineStatus::Stale);
}

fn done_session(narrator: &str) -> Session {
    let mut session = Session::from_text(
        "Narrator Test",
        "One line.",
        BookSettings::default(),
        Some(narrator.into()),
    )
    .unwrap();
    fs::write(session.audio_path("1").unwrap(), b"fake wav").unwrap();
    session
        .record_line_done("1", Some(narrator.into()), "fake".into(), 1.0)
        .unwrap();
    session
}
