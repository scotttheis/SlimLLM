use crate::narrators::{AccentTag, GenderTag, NarratorStore};
use crate::traits::VoiceRef;

#[test]
fn empty_store_points_at_the_standard_narrator_file() {
    let directory = tempfile::tempdir().unwrap();

    let store = NarratorStore::empty(directory.path());

    assert!(store.narrators().is_empty());
    assert_eq!(
        store.path,
        directory.path().join("audio").join("narrators.json")
    );
}

#[test]
fn update_persists_all_fields_and_reports_synthesis_changes() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    store.add_from_preset("Reader", "fake", "alice").unwrap();
    let mut edited = store.get("Reader").unwrap().clone();
    edited.name = "Narrator One".into();
    edited.voice = VoiceRef::Preset("bob".into());
    edited.speed = 1.4;
    edited.pitch_semitones = 2.0;
    edited.style = Some("warm".into());
    edited.color = [12, 34, 56, 255];
    edited.accent = AccentTag::Us;
    edited.gender = GenderTag::Female;

    let change = store.update("Reader", edited.clone()).unwrap();
    let reloaded = NarratorStore::load(directory.path()).unwrap();

    assert!(change.renamed);
    assert!(change.synthesis_changed);
    assert_eq!(reloaded.get("Reader"), None);
    assert_eq!(reloaded.get("Narrator One"), Some(&edited));
    assert!(
        !store
            .update("Narrator One", edited)
            .unwrap()
            .synthesis_changed
    );
}

#[test]
fn update_rejects_duplicate_names_without_changing_the_store() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    store.add_from_preset("One", "fake", "alice").unwrap();
    store.add_from_preset("Two", "fake", "bob").unwrap();
    let before = store.narrators().to_vec();
    let mut edited = store.get("One").unwrap().clone();
    edited.name = "two".into();

    assert!(store.update("One", edited).is_err());
    assert_eq!(store.narrators(), before);
}
