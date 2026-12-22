use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

use crate::book::BookSettings;
use crate::narrators::{AccentTag, GenderTag, NarratorStore};
use crate::session::Session;
use crate::traits::VoiceRef;
use crate::worker::{Job, NarratorSource};

#[test]
fn missing_narrator_file_loads_as_an_empty_store() {
    let directory = tempfile::tempdir().unwrap();

    let store = NarratorStore::load(directory.path()).unwrap();

    assert!(store.narrators().is_empty());
}

#[test]
fn preset_clip_and_prompt_narrators_round_trip_with_metadata() {
    let directory = tempfile::tempdir().unwrap();
    let clip = directory.path().join("reference.wav");
    write_wav(&clip, 3);
    fs::write(clip.with_extension("reference.txt"), "Reference words.").unwrap();
    let prompt = directory.path().join("voice.safetensors");
    fs::write(&prompt, b"converted prompt").unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();

    store
        .add_from_preset("Preset", "kokoro", "af_heart")
        .unwrap();
    store.add_from_clip("Clip", "vibevoice", &clip).unwrap();
    store
        .add_from_prompt("Prompt", "qwen3-tts", &prompt)
        .unwrap();
    store.set_color("Preset", [10, 20, 30, 255]).unwrap();
    store
        .set_tags("Preset", AccentTag::Us, GenderTag::Female)
        .unwrap();
    store.set_speed("Preset", 1.25).unwrap();
    store.set_pitch("Preset", -2.0).unwrap();

    let clip_narrator = store.get("Clip").unwrap();
    assert_eq!(
        clip_narrator.voice,
        VoiceRef::Clip {
            wav: clip,
            transcript: Some("Reference words.".into()),
        }
    );
    assert_eq!(store.get("Prompt").unwrap().voice, VoiceRef::Prompt(prompt));

    store.save().unwrap();
    let reloaded = NarratorStore::load(directory.path()).unwrap();

    assert_eq!(reloaded.narrators(), store.narrators());
    assert_eq!(reloaded.get("Preset").unwrap().color, [10, 20, 30, 255]);
    assert_eq!(reloaded.get("Preset").unwrap().accent, AccentTag::Us);
    assert_eq!(reloaded.get("Preset").unwrap().gender, GenderTag::Female);
}

#[test]
fn clips_shorter_than_three_seconds_are_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let clip = directory.path().join("short.wav");
    write_wav(&clip, 2);
    let mut store = NarratorStore::load(directory.path()).unwrap();

    let error = store
        .add_from_clip("Short", "vibevoice", &clip)
        .unwrap_err();

    assert!(error.to_string().contains("at least 3 seconds"));
    assert!(store.narrators().is_empty());
}

#[test]
fn unknown_narrator_format_version_is_an_error() {
    let directory = tempfile::tempdir().unwrap();
    let audio = directory.path().join("audio");
    fs::create_dir_all(&audio).unwrap();
    fs::write(
        audio.join("narrators.json"),
        br#"{"format_version":99,"narrators":[]}"#,
    )
    .unwrap();

    let error = NarratorStore::load(directory.path()).unwrap_err();

    assert!(error.to_string().contains("format_version 99"));
}

#[test]
fn narrator_filters_match_accent_and_gender_tags() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    for name in ["US woman", "UK man", "Other"] {
        store.add_from_preset(name, "fake", "alice").unwrap();
    }
    store
        .set_tags("US woman", AccentTag::Us, GenderTag::Female)
        .unwrap();
    store
        .set_tags("UK man", AccentTag::Uk, GenderTag::Male)
        .unwrap();
    store
        .set_tags("Other", AccentTag::Other, GenderTag::Other)
        .unwrap();

    assert_eq!(
        store
            .filtered(Some(AccentTag::Uk), None)
            .iter()
            .map(|narrator| narrator.name.as_str())
            .collect::<Vec<_>>(),
        vec!["UK man"]
    );
    assert_eq!(
        store
            .filtered(None, Some(GenderTag::Female))
            .iter()
            .map(|narrator| narrator.name.as_str())
            .collect::<Vec<_>>(),
        vec!["US woman"]
    );
    assert_eq!(store.filtered(None, None).len(), 3);
}

#[test]
fn speed_pitch_and_voice_updates_are_clamped_and_report_changes() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    store.add_from_preset("Reader", "fake", "alice").unwrap();

    assert!(store.set_speed("Reader", 10.0).unwrap());
    assert!(store.set_pitch("Reader", -30.0).unwrap());
    assert!(!store.set_speed("Reader", 2.0).unwrap());
    assert!(!store.set_pitch("Reader", -12.0).unwrap());
    assert!(
        store
            .set_voice(
                "Reader",
                "other-engine",
                VoiceRef::Preset("bob".into()),
                None
            )
            .unwrap()
    );

    let narrator = store.get("Reader").unwrap();
    assert_eq!(narrator.speed, 2.0);
    assert_eq!(narrator.pitch_semitones, -12.0);
    assert_eq!(narrator.engine, "other-engine");
    assert_eq!(narrator.voice, VoiceRef::Preset("bob".into()));
}

#[test]
fn a_narrator_from_an_unloaded_engine_is_explained_and_not_selectable() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    store
        .add_from_preset("Reader", "voice-engine", "alice")
        .unwrap();

    let narrator = store.get("Reader").unwrap();
    assert_eq!(
        narrator.needs_engine(Some("another-engine")),
        Some("needs voice-engine".into())
    );
    assert!(narrator.needs_engine(None).is_some());
    assert!(!store.selectable_for("Reader", Some("another-engine")));
    assert!(store.selectable_for("Reader", Some("voice-engine")));
    assert_eq!(store.required_engine("Reader"), Some("voice-engine".into()));
}

#[test]
fn a_store_locked_for_the_worker_rejects_a_narrator_from_another_engine() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    store
        .add_from_preset("Reader", "voice-engine", "alice")
        .unwrap();
    let source: Arc<dyn NarratorSource> = Arc::new(RwLock::new(store));
    let session = Session::from_text(
        "Book",
        "Hello.",
        BookSettings::default(),
        Some("Reader".into()),
    )
    .unwrap();
    let shared_session = Arc::new(Mutex::new(session));
    let plan = crate::worker_plan::snapshot_job(
        &shared_session,
        source.as_ref(),
        Job::GenerateAll,
        "another-engine".into(),
        24_000,
    );
    let Ok(plan) = plan else {
        panic!("worker plan should report the unavailable engine on its line");
    };

    assert_eq!(
        plan.lines[0].narrator,
        Some(Err("Narrator 'Reader' needs voice-engine.".into()))
    );
    assert_eq!(
        source.snapshot("Reader").map(|snapshot| snapshot.name),
        Some("Reader".into())
    );
}

fn write_wav(path: &Path, seconds: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 1_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for _ in 0..(spec.sample_rate * seconds) {
        writer.write_sample(0i16).unwrap();
    }
    writer.finalize().unwrap();
}
