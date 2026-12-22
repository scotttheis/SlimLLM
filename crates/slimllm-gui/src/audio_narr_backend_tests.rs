use std::fs;
use std::sync::{Arc, Mutex, RwLock};

use slimllm_audio::book::{BookSettings, LineStatus};
use slimllm_audio::narrators::NarratorStore;
use slimllm_audio::session::Session;
use slimllm_audio::traits::VoiceRef;
use slimllm_sound::wav::write_wav;

use super::run;
use crate::audio_narr::NarratorAction;

fn done_session(name: &str) -> Session {
    let mut session = Session::from_text(
        "Narrator Session",
        "One complete line.",
        BookSettings::default(),
        Some(name.into()),
    )
    .unwrap();
    let audio = session.audio_path("1").unwrap();
    fs::create_dir_all(audio.parent().unwrap()).unwrap();
    fs::write(audio, b"temporary fake wav").unwrap();
    session
        .record_line_done("1", Some(name.into()), "fake".into(), 1.0)
        .unwrap();
    session
}

fn reader_store() -> (tempfile::TempDir, RwLock<NarratorStore>) {
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    store.add_from_preset("Reader", "fake", "alice").unwrap();
    (directory, RwLock::new(store))
}

#[test]
fn narrator_speed_updates_stale_done_lines_in_the_working_session() {
    let (_directory, store) = reader_store();
    let session = Arc::new(Mutex::new(done_session("Reader")));
    let mut draft = store.read().unwrap().get("Reader").unwrap().clone();
    draft.speed = 1.4;

    let (selected, result) = run(
        &store,
        Some(Arc::clone(&session)),
        std::env::temp_dir(),
        None,
        NarratorAction::Update {
            old_name: "Reader".into(),
            narrator: draft,
        },
    );

    assert_eq!(selected.as_deref(), Some("Reader"));
    assert!(result.is_ok());
    assert_eq!(
        session.lock().unwrap().book().lines[0].status,
        LineStatus::Stale
    );
}

#[test]
fn pitch_voice_and_style_updates_stale_done_lines() {
    assert_update_stales(|draft| draft.pitch_semitones = 3.0);
    assert_update_stales(|draft| draft.voice = VoiceRef::Preset("bob".into()));
    assert_update_stales(|draft| draft.style = Some("warm".into()));
}

fn assert_update_stales(change: impl FnOnce(&mut slimllm_audio::narrators::Narrator)) {
    let (_directory, store) = reader_store();
    let session = Arc::new(Mutex::new(done_session("Reader")));
    let mut draft = store.read().unwrap().get("Reader").unwrap().clone();
    change(&mut draft);

    let (_, result) = run(
        &store,
        Some(Arc::clone(&session)),
        std::env::temp_dir(),
        None,
        NarratorAction::Update {
            old_name: "Reader".into(),
            narrator: draft,
        },
    );

    assert!(result.is_ok());
    assert_eq!(
        session.lock().unwrap().book().lines[0].status,
        LineStatus::Stale
    );
}

#[test]
fn renaming_keeps_line_references_and_deleting_returns_them_to_default() {
    let (_directory, store) = reader_store();
    let session = Arc::new(Mutex::new(done_session("Reader")));
    let mut draft = store.read().unwrap().get("Reader").unwrap().clone();
    draft.name = "Writer".into();

    assert!(
        run(
            &store,
            Some(Arc::clone(&session)),
            std::env::temp_dir(),
            None,
            NarratorAction::Update {
                old_name: "Reader".into(),
                narrator: draft,
            },
        )
        .1
        .is_ok()
    );
    {
        let session = session.lock().unwrap();
        assert_eq!(session.book().lines[0].narrator.as_deref(), Some("Writer"));
        assert_eq!(session.book().lines[0].status, LineStatus::Done);
    }

    assert!(
        run(
            &store,
            Some(Arc::clone(&session)),
            std::env::temp_dir(),
            Some("Writer".into()),
            NarratorAction::Delete {
                name: "Writer".into(),
            },
        )
        .1
        .is_ok()
    );
    let session = session.lock().unwrap();
    assert_eq!(session.book().lines[0].narrator, None);
    assert_eq!(session.book().lines[0].audio_narrator, None);
    assert_eq!(session.book().lines[0].status, LineStatus::Stale);
}

#[test]
fn short_reference_clip_returns_a_plain_three_second_message() {
    let directory = tempfile::tempdir().unwrap();
    let store = RwLock::new(NarratorStore::empty(directory.path()));
    let clip = directory.path().join("short.wav");
    write_wav(&clip, 1_000, &vec![0.0; 2_000]).unwrap();

    let (_, result) = run(
        &store,
        None,
        directory.path().to_path_buf(),
        None,
        NarratorAction::AddClip {
            name: "Short".into(),
            engine: "fake".into(),
            path: clip,
        },
    );

    assert_eq!(
        result.unwrap_err(),
        "Reference clips must be at least 3 seconds long."
    );
}
