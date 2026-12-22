use std::fs;

use crate::narrators::{NARRATOR_FORMAT_VERSION, NarratorStore};

#[test]
fn narrator_file_uses_the_supported_format_and_unknown_versions_fail() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    store.add_from_preset("Reader", "fake", "alice").unwrap();
    let path = directory.path().join("audio/narrators.json");
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();

    assert_eq!(json["format_version"], NARRATOR_FORMAT_VERSION);
    assert_eq!(json["narrators"].as_array().map(Vec::len), Some(1));

    fs::write(&path, br#"{"format_version":999,"narrators":[]}"#).unwrap();
    assert!(
        NarratorStore::load(directory.path())
            .unwrap_err()
            .to_string()
            .contains("format_version 999")
    );
}
