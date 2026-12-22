use std::fs;

use super::{PlaceEntry, Places};
use crate::models::Kind;

fn entry(id: &str, kind: Kind, path: &std::path::Path) -> PlaceEntry {
    PlaceEntry {
        id: id.to_owned(),
        kind,
        path: path.to_path_buf(),
        found_in: Some("LM Studio".to_owned()),
    }
}

#[test]
fn round_trip_and_replace() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.gguf");
    fs::write(&file, b"x").unwrap();
    let mut places = Places::default();
    places.set(entry("found:a", Kind::Chat, &file));
    places.set(entry("found:a", Kind::Chat, &file));
    places.set(entry("kokoro", Kind::Audio, tmp.path()));
    places.save(tmp.path()).unwrap();
    places.save(tmp.path()).unwrap();

    let loaded = Places::load(tmp.path());
    assert_eq!(loaded, places);
    assert_eq!(loaded.get("kokoro").map(|e| e.kind), Some(Kind::Audio));
    assert_eq!(loaded.chat_files(), vec![file]);
}

#[test]
fn stale_paths_are_dropped_on_load() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("gone.gguf");
    fs::write(&file, b"x").unwrap();
    let mut places = Places::default();
    places.set(entry("found:gone", Kind::Chat, &file));
    places.save(tmp.path()).unwrap();
    fs::remove_file(&file).unwrap();

    let loaded = Places::load(tmp.path());
    assert!(loaded.get("found:gone").is_none());
    assert!(loaded.chat_files().is_empty());
}
