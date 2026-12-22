use std::path::Path;

use crate::error::AudioError;
use crate::import_txt::{decode_text, read_text_file};

#[test]
fn decodes_supported_text_encodings() {
    let cases: &[(&str, &[u8], &str)] = &[
        ("UTF-8", b"hello \xe2\x98\x83", "hello ☃"),
        ("UTF-8 BOM", b"\xef\xbb\xbfhello", "hello"),
        (
            "UTF-8 BOM followed by UTF-16-looking fallback bytes",
            b"\xef\xbb\xbf\xff\xfeA\0",
            "\u{00ff}\u{00fe}A\0",
        ),
        ("UTF-16 LE BOM", b"\xff\xfeh\0i\0", "hi"),
        ("UTF-16 BE BOM", b"\xfe\xff\0h\0i", "hi"),
        ("Windows-1252 fallback", b"price: \x80", "price: €"),
        ("empty bytes", b"", ""),
    ];

    for (encoding, bytes, expected) in cases {
        assert_eq!(decode_text(bytes), *expected, "{encoding}");
    }
}

#[test]
fn malformed_utf16_is_decoded_lossily() {
    assert_eq!(decode_text(b"\xff\xfe\x00\xd8"), "�");
}

#[test]
fn reads_an_empty_text_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.txt");
    std::fs::write(&path, []).unwrap();

    assert_eq!(read_text_file(&path).unwrap(), "");
}

#[test]
fn missing_text_file_error_keeps_its_path() {
    let path = Path::new("missing-import.txt");

    let error = read_text_file(path).unwrap_err();
    assert!(matches!(
        &error,
        AudioError::Import { path: error_path, .. } if error_path == path
    ));
    assert!(error.to_string().contains("missing-import.txt"));
}
