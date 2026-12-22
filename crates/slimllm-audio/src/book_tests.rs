use std::fs;

use crate::book::{Book, BookLine, BookSettings, LineStatus, SplitMode, list_books, load_book};
use crate::session::Session;
use sha2::{Digest, Sha256};

fn settings() -> BookSettings {
    BookSettings {
        pause_line_ms: 7_500,
        pause_sentence_ms: 5_250,
        split: SplitMode::Paragraph,
    }
}

#[test]
fn saved_book_round_trips_and_is_listed() {
    let root = tempfile::tempdir().unwrap();
    let source = "First paragraph.\n\nSecond paragraph.";
    let session = Session::from_text("My Book", source, settings(), Some("Reader".into())).unwrap();
    let target = root.path().join("My Book");

    session.save_to(&target).unwrap();

    let loaded = load_book(&target).unwrap();
    assert_eq!(&loaded, session.book());
    assert_eq!(
        fs::read_to_string(target.join("source.txt")).unwrap(),
        source
    );
    assert_eq!(loaded.format_version, 1);
    assert_eq!(loaded.lines.len(), 2);
    assert_eq!(loaded.lines[0].status, LineStatus::None);
    assert_eq!(loaded.lines[0].text, "First paragraph.");
    assert_eq!(loaded.lines[1].text, "Second paragraph.");
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(target.join("book.json")).unwrap()).unwrap();
    assert_eq!(json["settings"]["split"], "paragraph");
    assert_eq!(json["lines"][0]["status"], "none");
    assert_eq!(list_books(root.path()).unwrap()[0].name, "My Book");
}

#[test]
fn save_never_replaces_a_different_book_or_a_foreign_folder() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("Pasted Text");
    let first = Session::from_text("Pasted Text", "First book.", settings(), None).unwrap();
    first.save_to(&target).unwrap();
    first.save_to(&target).unwrap(); // the same book saves again

    let other = Session::from_text("Pasted Text", "Another book.", settings(), None).unwrap();
    let error = other.save_to(&target).unwrap_err().to_string();
    assert!(error.contains("different book"), "{error}");
    assert_eq!(
        fs::read_to_string(target.join("source.txt")).unwrap(),
        "First book."
    );

    let foreign = root.path().join("Notes");
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("todo.txt"), "mine").unwrap();
    let notes = Session::from_text("Notes", "Text.", settings(), None).unwrap();
    let error = notes.save_to(&foreign).unwrap_err().to_string();
    assert!(error.contains("not a saved book"), "{error}");
    assert_eq!(
        fs::read_to_string(foreign.join("todo.txt")).unwrap(),
        "mine"
    );
    assert!(!foreign.join("book.json").exists());
}

#[test]
fn invalid_book_names_are_refused_before_a_session_is_created() {
    for name in [
        "",
        " ",
        ".",
        "..",
        "../escape",
        "nested/book",
        "nested\\book",
        "a..b",
        "CON",
        "NUL.txt",
        "COM1",
        ".slimllm-book-transaction-reserved",
    ] {
        assert!(
            Session::from_text(name, "Text.", settings(), None).is_err(),
            "name {name:?}"
        );
    }
}

#[test]
fn line_ids_cannot_name_windows_devices() {
    let line = BookLine::new("NUL", "Spoken line.", None);
    assert!(Book::new("Valid", "Source.", BookSettings::default(), vec![line]).is_err());
}

#[test]
fn unsupported_book_versions_and_source_hash_changes_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    let session = Session::from_text("Valid", "Original text.", settings(), None).unwrap();
    let target = root.path().join("Valid");
    session.save_to(&target).unwrap();

    let manifest = target.join("book.json");
    let original = fs::read(&manifest).unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&original).unwrap();
    json["format_version"] = 99.into();
    fs::write(&manifest, serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(load_book(&target).is_err());

    json["format_version"] = 1.into();
    fs::write(&manifest, serde_json::to_vec(&json).unwrap()).unwrap();
    fs::write(target.join("source.txt"), "Changed text.").unwrap();
    assert!(load_book(&target).is_err());

    fs::write(target.join("source.txt"), "Original text.").unwrap();
    json["lines"][0].as_object_mut().unwrap().remove("failure");
    fs::write(&manifest, serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(load_book(&target).is_err());
}

#[test]
fn missing_audio_is_allowed_only_for_stale_or_none_lines() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Saved");
    fs::create_dir_all(folder.join("audio")).unwrap();
    fs::write(folder.join("source.txt"), "Source.").unwrap();
    let line = BookLine {
        id: "line-1".into(),
        text: "Spoken line.".into(),
        narrator: None,
        status: LineStatus::Done,
        audio: Some("audio/line-1.wav".into()),
        audio_narrator: Some("Reader".into()),
        audio_engine: Some("FakeEngine".into()),
        duration: Some(1.0),
        failure: None,
    };
    let book = Book::new(
        "Saved",
        "Source.",
        BookSettings::default(),
        vec![line.clone()],
    )
    .unwrap();
    fs::write(folder.join("book.json"), serde_json::to_vec(&book).unwrap()).unwrap();
    assert!(load_book(&folder).is_err());

    let mut line = line;
    line.status = LineStatus::Stale;
    let book = Book::new("Saved", "Source.", BookSettings::default(), vec![line]).unwrap();
    fs::write(folder.join("book.json"), serde_json::to_vec(&book).unwrap()).unwrap();
    assert!(load_book(&folder).is_ok());
}

#[test]
fn interrupted_save_restores_the_previous_book_when_the_target_is_missing() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("Recovered");
    let original = Session::from_text("Recovered", "Old source.", settings(), None).unwrap();
    original.save_to(&target).unwrap();
    let candidate = root.path().join("candidate");
    let replacement = Session::from_text("Recovered", "New source.", settings(), None).unwrap();
    replacement.save_to(&candidate).unwrap();

    let backup = root
        .path()
        .join(".slimllm-book-transaction-Recovered.backup");
    fs::rename(&target, &backup).unwrap();
    write_save_journal(
        root.path(),
        "Recovered",
        &fs::read(candidate.join("book.json")).unwrap(),
    );

    let reopened = Session::open(&target).unwrap();

    assert_eq!(reopened.source(), "Old source.");
    assert!(target.join("book.json").is_file());
    assert!(!backup.exists());
}

#[test]
fn interrupted_save_keeps_a_valid_new_book_and_cleans_its_backup() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("Recovered");
    let original = Session::from_text("Recovered", "Old source.", settings(), None).unwrap();
    original.save_to(&target).unwrap();
    let candidate = root.path().join("candidate");
    let replacement = Session::from_text("Recovered", "New source.", settings(), None).unwrap();
    replacement.save_to(&candidate).unwrap();

    let backup = root
        .path()
        .join(".slimllm-book-transaction-Recovered.backup");
    fs::rename(&target, &backup).unwrap();
    fs::rename(&candidate, &target).unwrap();
    write_save_journal(
        root.path(),
        "Recovered",
        &fs::read(target.join("book.json")).unwrap(),
    );

    let reopened = Session::open(&target).unwrap();

    assert_eq!(reopened.source(), "New source.");
    assert!(!backup.exists());
    assert!(
        !root
            .path()
            .join(".slimllm-book-transaction-Recovered.json")
            .exists()
    );
}

#[test]
fn recovery_journals_cannot_name_a_parent_folder_as_the_target() {
    let root = tempfile::tempdir().unwrap();
    let books = root.path().join("books");
    fs::create_dir(&books).unwrap();
    let journal = books.join(format!("{}...json", crate::book::BOOK_TRANSACTION_PREFIX));
    fs::write(
        journal,
        br#"{"format_version":1,"target_name":"..","manifest_sha256":"0000000000000000000000000000000000000000000000000000000000000000"}"#,
    )
    .unwrap();

    assert!(list_books(&books).is_err());
    assert!(root.path().join("books").is_dir());
}

fn write_save_journal(parent: &std::path::Path, target_name: &str, manifest: &[u8]) {
    let journal = serde_json::json!({
        "format_version": 1,
        "target_name": target_name,
        "manifest_sha256": hex::encode(Sha256::digest(manifest)),
    });
    let path = parent.join(format!(".slimllm-book-transaction-{target_name}.json"));
    fs::write(path, serde_json::to_vec(&journal).unwrap()).unwrap();
}
