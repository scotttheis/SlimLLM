use std::fs;
use std::path::{Path, PathBuf};

use crate::AudioConfig;
use crate::book::{Book, BookLine, BookSettings, LineStatus, SplitMode};
use crate::session::Session;

fn done_line(id: &str, text: &str) -> BookLine {
    BookLine {
        id: id.into(),
        text: text.into(),
        narrator: Some("Original narrator".into()),
        status: LineStatus::Done,
        audio: Some(format!("audio/{id}.wav")),
        audio_narrator: Some("Original narrator".into()),
        audio_engine: Some("FakeEngine".into()),
        duration: Some(1.25),
        failure: None,
    }
}

fn saved_book(folder: &Path, lines: Vec<BookLine>) -> PathBuf {
    let source = "Original source.";
    let book = Book::new(
        "Saved Book",
        source,
        BookSettings {
            pause_line_ms: 100,
            pause_sentence_ms: 50,
            split: SplitMode::Sentence,
        },
        lines,
    )
    .unwrap();
    fs::create_dir_all(folder.join("audio")).unwrap();
    fs::write(folder.join("source.txt"), source).unwrap();
    for line in &book.lines {
        if line.audio.is_some() {
            fs::write(
                folder.join(format!("audio/{}.wav", line.id)),
                b"fake wav bytes",
            )
            .unwrap();
        }
    }
    fs::write(
        folder.join("book.json"),
        serde_json::to_vec_pretty(&book).unwrap(),
    )
    .unwrap();
    folder.to_path_buf()
}

#[test]
fn opening_and_editing_a_book_does_not_change_the_saved_copy() {
    let root = tempfile::tempdir().unwrap();
    let folder = saved_book(
        root.path().join("book").as_path(),
        vec![done_line("line-1", "Saved line.")],
    );
    let manifest_before = fs::read(folder.join("book.json")).unwrap();
    let source_before = fs::read(folder.join("source.txt")).unwrap();
    let wav_before = fs::read(folder.join("audio/line-1.wav")).unwrap();

    let mut session = Session::open(&folder).unwrap();
    session.edit_line_text("line-1", "Working edit.").unwrap();
    session
        .set_line_narrator("line-1", Some("New narrator".into()))
        .unwrap();

    assert_eq!(session.book().lines[0].status, LineStatus::Stale);
    assert_eq!(fs::read(folder.join("book.json")).unwrap(), manifest_before);
    assert_eq!(fs::read(folder.join("source.txt")).unwrap(), source_before);
    assert_eq!(
        fs::read(folder.join("audio/line-1.wav")).unwrap(),
        wav_before
    );
}

#[test]
fn importing_text_with_a_saved_name_does_not_touch_saved_work() {
    let root = tempfile::tempdir().unwrap();
    let folder = saved_book(
        root.path().join("book").as_path(),
        vec![done_line("line-1", "Saved line.")],
    );
    let manifest_before = fs::read(folder.join("book.json")).unwrap();
    let source_before = fs::read(folder.join("source.txt")).unwrap();

    let imported = Session::from_text(
        "Saved Book",
        "Different imported text.",
        BookSettings::default(),
        None,
    )
    .unwrap();

    assert_eq!(imported.book().name, "Saved Book");
    assert_eq!(fs::read(folder.join("book.json")).unwrap(), manifest_before);
    assert_eq!(fs::read(folder.join("source.txt")).unwrap(), source_before);
}

#[test]
fn saving_removes_only_unreferenced_wavs_directly_under_audio() {
    let root = tempfile::tempdir().unwrap();
    let folder = saved_book(
        root.path().join("book").as_path(),
        vec![done_line("line-1", "Saved line.")],
    );
    fs::write(folder.join("audio/orphan.wav"), b"orphan").unwrap();
    fs::write(folder.join("audio/notes.txt"), b"keep this").unwrap();
    fs::write(folder.join("audio/keep.bin"), b"keep this too").unwrap();
    fs::create_dir(folder.join("audio/archive")).unwrap();
    fs::write(folder.join("audio/archive/old.wav"), b"nested file").unwrap();
    fs::write(folder.join("outside.wav"), b"outside audio directory").unwrap();

    let session = Session::open(&folder).unwrap();
    session.save_to(&folder).unwrap();

    assert!(folder.join("audio/line-1.wav").is_file());
    assert!(!folder.join("audio/orphan.wav").exists());
    assert_eq!(
        fs::read(folder.join("audio/notes.txt")).unwrap(),
        b"keep this"
    );
    assert_eq!(
        fs::read(folder.join("audio/keep.bin")).unwrap(),
        b"keep this too"
    );
    assert_eq!(
        fs::read(folder.join("audio/archive/old.wav")).unwrap(),
        b"nested file"
    );
    assert_eq!(
        fs::read(folder.join("outside.wav")).unwrap(),
        b"outside audio directory"
    );
}

#[test]
fn a_damaged_open_is_rejected_without_resetting_the_current_session() {
    let root = tempfile::tempdir().unwrap();
    let damaged = saved_book(
        root.path().join("damaged").as_path(),
        vec![done_line("line-1", "Saved line.")],
    );
    let manifest = damaged.join("book.json");
    let mut json: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    json["format_version"] = 42.into();
    fs::write(&manifest, serde_json::to_vec(&json).unwrap()).unwrap();
    let damaged_bytes = fs::read(&manifest).unwrap();

    let mut current =
        Session::from_text("Current", "Current text.", BookSettings::default(), None).unwrap();
    let working_path = current.working_dir().to_path_buf();
    let book_before = current.book().clone();
    let source_before = current.source().to_owned();

    assert!(current.open_saved(&damaged).is_err());

    assert_eq!(current.book(), &book_before);
    assert_eq!(current.source(), source_before);
    assert!(working_path.is_dir());
    assert_eq!(fs::read(&manifest).unwrap(), damaged_bytes);
}

#[test]
fn editing_text_or_narrator_marks_only_done_lines_stale() {
    let root = tempfile::tempdir().unwrap();
    let folder = saved_book(
        root.path().join("book").as_path(),
        vec![
            done_line("text", "First."),
            done_line("narrator", "Second."),
            {
                let mut line = done_line("untouched", "Third.");
                line.status = LineStatus::None;
                line.audio = None;
                line.audio_narrator = None;
                line.audio_engine = None;
                line.duration = None;
                line
            },
        ],
    );
    let mut session = Session::open(&folder).unwrap();

    session.edit_line_text("text", "Edited first.").unwrap();
    session
        .set_line_narrator("narrator", Some("Other narrator".into()))
        .unwrap();

    assert_eq!(session.book().lines[0].status, LineStatus::Stale);
    assert_eq!(session.book().lines[1].status, LineStatus::Stale);
    assert_eq!(session.book().lines[2].status, LineStatus::None);
}

#[test]
fn changing_narrator_settings_stales_its_completed_lines_only() {
    let root = tempfile::tempdir().unwrap();
    let folder = saved_book(
        root.path().join("book").as_path(),
        vec![
            done_line("first", "First."),
            done_line("second", "Second."),
            {
                let mut line = done_line("untouched", "Third.");
                line.narrator = Some("Another narrator".into());
                line.status = LineStatus::None;
                line.audio = None;
                line.audio_narrator = None;
                line.audio_engine = None;
                line.duration = None;
                line
            },
        ],
    );
    let mut session = Session::open(&folder).unwrap();

    assert_eq!(session.mark_narrator_stale("Original narrator").unwrap(), 2);

    assert_eq!(session.book().lines[0].status, LineStatus::Stale);
    assert_eq!(session.book().lines[1].status, LineStatus::Stale);
    assert_eq!(session.book().lines[2].status, LineStatus::None);
}

#[test]
fn saving_uses_the_resolved_books_folder() {
    let root = tempfile::tempdir().unwrap();
    let books = root.path().join("custom-books");
    let config = AudioConfig {
        books_dir: Some(books.clone()),
        ..AudioConfig::default()
    };
    let session = Session::from_text(
        "Configured",
        "Imported text.",
        BookSettings::default(),
        None,
    )
    .unwrap();

    let saved = session.save(root.path(), &config).unwrap();

    assert_eq!(saved, books.join("Configured"));
    assert!(saved.join("book.json").is_file());
}

#[test]
fn saving_through_a_parent_alias_cannot_replace_the_private_working_folder() {
    let session =
        Session::from_text("Protected", "Unsaved text.", BookSettings::default(), None).unwrap();
    let working = session.working_dir().to_path_buf();
    let parent = working.parent().unwrap();
    let detour = tempfile::Builder::new()
        .prefix("book-path-alias-")
        .tempdir_in(parent)
        .unwrap();
    let alias = detour.path().join("..").join(working.file_name().unwrap());

    assert!(session.save_to(&alias).is_err());
    assert!(working.join("book.json").is_file());
}

#[test]
fn generated_and_failed_line_state_is_saved_in_the_book() {
    let root = tempfile::tempdir().unwrap();
    let mut session = Session::from_text(
        "Generated",
        "First. Second.",
        BookSettings::default(),
        Some("Reader".into()),
    )
    .unwrap();
    fs::write(session.audio_path("1").unwrap(), b"fake wav").unwrap();

    session
        .record_line_done("1", Some("Reader".into()), "FakeEngine".into(), 1.5)
        .unwrap();
    session
        .record_line_failure("2", "synthesis failed")
        .unwrap();
    let target = root.path().join("Generated");
    session.save_to(&target).unwrap();

    // The open book has the sound; the saved one does not.
    assert_eq!(session.book().lines[0].status, LineStatus::Done);
    assert_eq!(
        session.book().lines[0].audio.as_deref(),
        Some("audio/1.wav")
    );
    let loaded = crate::book::load_book(&target).unwrap();
    assert_eq!(loaded.lines[0].status, LineStatus::None);
    assert_eq!(loaded.lines[0].audio, None);
    assert_eq!(loaded.lines[0].duration, None);
    assert_eq!(fs::read_dir(target.join("audio")).unwrap().count(), 0);
    assert_eq!(loaded.lines[1].status, LineStatus::Failed);
    assert_eq!(loaded.lines[1].failure.as_deref(), Some("synthesis failed"));
}

#[test]
fn saving_keeps_the_sound_an_older_version_saved_and_adds_none() {
    let root = tempfile::tempdir().unwrap();
    let folder = saved_book(
        root.path().join("book").as_path(),
        vec![done_line("line-1", "One."), done_line("line-2", "Two.")],
    );
    let old = fs::read(folder.join("audio/line-1.wav")).unwrap();
    let mut session = Session::open(&folder).unwrap();
    fs::write(session.audio_path("line-1").unwrap(), b"made again").unwrap();
    session
        .record_line_done("line-1", None, "New".into(), 9.0)
        .unwrap();
    session.save_to(&folder).unwrap();

    assert_eq!(fs::read(folder.join("audio/line-1.wav")).unwrap(), old);
    let loaded = crate::book::load_book(&folder).unwrap();
    assert_eq!(loaded.lines[0].status, LineStatus::Stale);
    assert_ne!(loaded.lines[0].duration, Some(9.0));
    assert_eq!(loaded.lines[1].status, LineStatus::Done);
}

#[test]
fn working_folders_of_ended_programs_are_swept() {
    let temp = tempfile::tempdir().unwrap();
    let make = |name: &str, sound: bool| {
        let folder = temp.path().join(name);
        fs::create_dir(&folder).unwrap();
        if sound {
            fs::write(folder.join("1.wav"), b"sound").unwrap();
        }
        folder
    };
    let ended = make("slimllm-audio-session-7-abc", true);
    let running = make("slimllm-audio-session-8-abc", true);
    let old_empty = make("slimllm-audio-session-Abc", false);
    let old_full = make("slimllm-audio-session-Xyz", true);
    let other = make("someone-else", true);
    crate::session::sweep(temp.path(), &|pid| pid == 8);
    assert!(!ended.exists() && !old_empty.exists());
    assert!(running.exists() && old_full.exists() && other.exists());
}

#[test]
fn book_name_and_settings_edits_are_validated_and_saved() {
    let root = tempfile::tempdir().unwrap();
    let config = AudioConfig::default();
    let mut session =
        Session::from_text("Original", "Imported text.", BookSettings::default(), None).unwrap();
    let settings = BookSettings {
        pause_line_ms: 1250,
        pause_sentence_ms: 500,
        split: SplitMode::Paragraph,
    };

    assert!(session.rename_book("bad/name").is_err());
    assert_eq!(session.book().name, "Original");
    session.rename_book("Renamed").unwrap();
    session.set_settings(settings.clone()).unwrap();
    let target = session.save(root.path(), &config).unwrap();

    assert_eq!(target, root.path().join("audio/books/Renamed"));
    assert_eq!(crate::book::load_book(&target).unwrap().settings, settings);
}

#[test]
fn dropping_a_session_removes_its_private_working_folder() {
    let session =
        Session::from_text("Temporary", "Unsaved text.", BookSettings::default(), None).unwrap();
    let working_path = session.working_dir().to_path_buf();
    assert!(working_path.is_dir());

    drop(session);

    assert!(!working_path.exists());
}

#[test]
fn clearing_narrators_restores_the_audio_narrator_for_generated_lines() {
    let mut session = Session::from_text(
        "Narrators",
        "Generated. Plain. Also plain.",
        BookSettings::default(),
        Some("Current narrator".into()),
    )
    .unwrap();
    fs::write(session.audio_path("1").unwrap(), b"fake wav").unwrap();
    session
        .record_line_done(
            "1",
            Some("Recorded narrator".into()),
            "FakeEngine".into(),
            1.0,
        )
        .unwrap();
    session
        .set_line_narrator("1", Some("Changed narrator".into()))
        .unwrap();

    assert_eq!(session.clear_narrators().unwrap(), 3);

    assert_eq!(
        session.book().lines[0].narrator.as_deref(),
        Some("Recorded narrator")
    );
    assert_eq!(session.book().lines[0].status, LineStatus::Stale);
    assert_eq!(session.book().lines[1].narrator, None);
    assert_eq!(session.book().lines[2].narrator, None);
}

#[test]
fn clearing_generated_resets_status_metadata_and_only_removes_its_wavs() {
    let mut session = Session::from_text(
        "Generated",
        "Done. Stale. Failed. None.",
        BookSettings::default(),
        Some("Reader".into()),
    )
    .unwrap();
    for id in ["1", "2", "3"] {
        fs::write(session.audio_path(id).unwrap(), format!("wav {id}")).unwrap();
        session
            .record_line_done(id, Some("Reader".into()), "FakeEngine".into(), 1.0)
            .unwrap();
    }
    session.edit_line_text("2", "Edited stale line.").unwrap();
    session
        .record_line_failure("3", "synthesis failed")
        .unwrap();
    fs::write(session.working_dir().join("audio/notes.txt"), b"keep").unwrap();

    assert_eq!(session.clear_generated().unwrap(), 3);

    for line in &session.book().lines[..3] {
        assert_eq!(line.status, LineStatus::None);
        assert_eq!(line.audio, None);
        assert_eq!(line.audio_narrator, None);
        assert_eq!(line.audio_engine, None);
        assert_eq!(line.duration, None);
        assert_eq!(line.failure, None);
        assert!(!session.audio_path(&line.id).unwrap().exists());
    }
    assert_eq!(session.book().lines[3].status, LineStatus::None);
    assert!(session.working_dir().join("audio/notes.txt").is_file());
}
