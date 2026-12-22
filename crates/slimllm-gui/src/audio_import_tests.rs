use std::fs;
use std::path::Path;

use crate::audio_book::AudioBookState;
use slimllm_audio::book::{BookSettings, SplitMode};
use slimllm_audio::session::Session;

use super::{import_pasted_text, import_path};

fn epub_bytes() -> Vec<u8> {
    let entries = [
        ("mimetype", "application/epub+zip"),
        (
            "META-INF/container.xml",
            r#"<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#,
        ),
        (
            "OPS/book.opf",
            r#"<package><manifest><item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="chapter"/></spine></package>"#,
        ),
        (
            "OPS/chapter.xhtml",
            "<html><body><p>Chapter one.</p><p>Chapter two!</p></body></html>",
        ),
    ];
    let mut archive = Vec::new();
    let mut directory = Vec::new();
    for (name, text) in entries {
        let name_bytes = name.as_bytes();
        let data = text.as_bytes();
        let checksum = crc32(data);
        let offset = u32::try_from(archive.len()).unwrap();
        archive.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        archive.extend_from_slice(&20_u16.to_le_bytes());
        archive.extend_from_slice(&0_u16.to_le_bytes());
        archive.extend_from_slice(&0_u16.to_le_bytes());
        archive.extend_from_slice(&0_u32.to_le_bytes());
        archive.extend_from_slice(&checksum.to_le_bytes());
        archive.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
        archive.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
        archive.extend_from_slice(&u16::try_from(name_bytes.len()).unwrap().to_le_bytes());
        archive.extend_from_slice(&0_u16.to_le_bytes());
        archive.extend_from_slice(name_bytes);
        archive.extend_from_slice(data);

        directory.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        directory.extend_from_slice(&20_u16.to_le_bytes());
        directory.extend_from_slice(&20_u16.to_le_bytes());
        directory.extend_from_slice(&0_u16.to_le_bytes());
        directory.extend_from_slice(&0_u16.to_le_bytes());
        directory.extend_from_slice(&0_u32.to_le_bytes());
        directory.extend_from_slice(&checksum.to_le_bytes());
        directory.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
        directory.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
        directory.extend_from_slice(&u16::try_from(name_bytes.len()).unwrap().to_le_bytes());
        directory.extend_from_slice(&0_u16.to_le_bytes());
        directory.extend_from_slice(&0_u16.to_le_bytes());
        directory.extend_from_slice(&0_u16.to_le_bytes());
        directory.extend_from_slice(&0_u16.to_le_bytes());
        directory.extend_from_slice(&0_u32.to_le_bytes());
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(name_bytes);
    }
    let directory_offset = u32::try_from(archive.len()).unwrap();
    let directory_size = u32::try_from(directory.len()).unwrap();
    archive.extend_from_slice(&directory);
    archive.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    archive.extend_from_slice(&0_u16.to_le_bytes());
    archive.extend_from_slice(&0_u16.to_le_bytes());
    archive.extend_from_slice(&u16::try_from(entries.len()).unwrap().to_le_bytes());
    archive.extend_from_slice(&u16::try_from(entries.len()).unwrap().to_le_bytes());
    archive.extend_from_slice(&directory_size.to_le_bytes());
    archive.extend_from_slice(&directory_offset.to_le_bytes());
    archive.extend_from_slice(&0_u16.to_le_bytes());
    archive
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut checksum = u32::MAX;
    for byte in bytes {
        checksum ^= u32::from(*byte);
        for _ in 0..8 {
            checksum = (checksum >> 1) ^ (0xedb8_8320 & (0_u32.wrapping_sub(checksum & 1)));
        }
    }
    !checksum
}

fn write_epub(path: &Path) {
    fs::write(path, epub_bytes()).unwrap();
}

#[test]
fn txt_import_uses_the_file_name_default_split_and_private_session() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("A Book.txt");
    fs::write(&path, "First sentence.\nSecond sentence!").unwrap();

    let session = import_path(&path).unwrap();

    assert_eq!(session.book().name, "A Book");
    assert_eq!(session.book().settings.split, SplitMode::Sentence);
    assert_eq!(session.book().settings, BookSettings::default());
    assert_eq!(
        session
            .book()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        ["First sentence.", "Second sentence!"]
    );
    assert!(session.working_dir().is_dir());
}

#[test]
fn epub_import_reads_spine_text_and_uses_the_file_name() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Chapters.epub");
    write_epub(&path);

    let session = import_path(&path).unwrap();

    assert_eq!(session.book().name, "Chapters");
    assert_eq!(
        session
            .book()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        ["Chapter one.", "Chapter two!"]
    );
}

#[test]
fn pasted_text_and_html_build_a_named_book_from_injected_clipboard_data() {
    let plain = import_pasted_text(None, "First pasted line.\nSecond pasted line?").unwrap();
    assert_eq!(plain.book().name, "Pasted Text");
    assert_eq!(plain.book().lines[0].text, "First pasted line.");
    assert_eq!(plain.book().lines[1].text, "Second pasted line?");

    let html = import_pasted_text(Some("<p>One block.</p><p>Next block!</p>"), "fallback").unwrap();
    assert_eq!(html.book().lines[0].text, "One block.");
    assert_eq!(html.book().lines[1].text, "Next block!");
}

#[test]
fn malformed_import_keeps_the_old_table_and_shows_plain_error_text() {
    let temp = tempfile::tempdir().unwrap();
    let bad = temp.path().join("bad.epub");
    fs::write(&bad, b"not an EPUB").unwrap();
    let original =
        Session::from_text("Keep me", "Original row.", BookSettings::default(), None).unwrap();
    let mut state = AudioBookState::default();
    state.install_session(original);
    let rows = state.rows.clone();
    let version = state.row_version;
    state.begin_import();

    let result = import_path(&bad).map_err(|error| error.clone());
    state.finish_import(result);

    assert_eq!(state.book_name(), Some("Keep me"));
    assert_eq!(state.rows, rows);
    assert_eq!(state.row_version, version);
    assert!(
        state
            .message
            .as_deref()
            .is_some_and(|message| message.contains("bad.epub"))
    );
    assert!(!state.importing);
}

#[test]
fn importing_a_file_with_a_saved_book_name_never_changes_the_saved_folder() {
    let temp = tempfile::tempdir().unwrap();
    let saved = temp.path().join("books/Same Name");
    let saved_session =
        Session::from_text("Same Name", "Saved text.", BookSettings::default(), None).unwrap();
    saved_session.save_to(&saved).unwrap();
    let manifest_before = fs::read(saved.join("book.json")).unwrap();
    let source_before = fs::read(saved.join("source.txt")).unwrap();
    let imported_path = temp.path().join("Same Name.txt");
    fs::write(&imported_path, "New imported text.").unwrap();

    let imported = import_path(&imported_path).unwrap();

    assert_eq!(imported.book().name, "Same Name");
    assert_eq!(imported.book().lines[0].text, "New imported text.");
    assert_eq!(fs::read(saved.join("book.json")).unwrap(), manifest_before);
    assert_eq!(fs::read(saved.join("source.txt")).unwrap(), source_before);
}

#[test]
fn unsupported_dropped_file_extension_returns_a_plain_message() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("notes.pdf");
    fs::write(&path, b"not a supported book").unwrap();

    let error = match import_path(&path) {
        Ok(_) => panic!("unsupported extension was imported"),
        Err(error) => error,
    };

    assert_eq!(error, "Only .txt and .epub files can be opened.");
}
