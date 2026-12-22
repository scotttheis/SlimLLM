use std::fs;
use std::path::Path;

use crate::narrators::{ClipCloneMode, NarratorStore};
use crate::traits::VoiceRef;

#[test]
fn reference_clip_requires_three_seconds_and_uses_its_transcript() {
    let directory = tempfile::tempdir().unwrap();
    let short = directory.path().join("short.wav");
    let valid = directory.path().join("valid.wav");
    write_wav(&short, 2);
    write_wav(&valid, 3);
    fs::write(
        valid.with_extension("reference.txt"),
        "  Read this text. \n",
    )
    .unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();

    assert!(
        store
            .add_from_clip("Short", "fake", &short)
            .unwrap_err()
            .to_string()
            .contains("at least 3 seconds")
    );
    store.add_from_clip("Valid", "fake", &valid).unwrap();

    assert_eq!(
        store.get("Valid").map(|narrator| &narrator.voice),
        Some(&VoiceRef::Clip {
            wav: valid,
            transcript: Some("Read this text.".into()),
        })
    );
}

#[test]
fn clone_mode_chooses_whether_the_transcript_is_kept() {
    let directory = tempfile::tempdir().unwrap();
    let with_text = directory.path().join("with.wav");
    let without_text = directory.path().join("without.wav");
    write_wav(&with_text, 3);
    write_wav(&without_text, 3);
    fs::write(with_text.with_extension("reference.txt"), "Words.").unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();

    store
        .add_from_clip_mode("Voice", "fake", &with_text, ClipCloneMode::XVector)
        .unwrap();
    store
        .add_from_clip_mode("Words", "fake", &with_text, ClipCloneMode::Icl)
        .unwrap();
    let refused = store
        .add_from_clip_mode("NoWords", "fake", &without_text, ClipCloneMode::Icl)
        .unwrap_err()
        .to_string();

    let transcript = |name: &str| match store.get(name).map(|n| &n.voice) {
        Some(VoiceRef::Clip { transcript, .. }) => transcript.clone(),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(transcript("Voice"), None);
    assert_eq!(transcript("Words").as_deref(), Some("Words."));
    assert!(refused.contains("reference.txt"), "{refused}");
    assert!(store.get("NoWords").is_none());
    assert_eq!(ClipCloneMode::parse(" ICL "), Some(ClipCloneMode::Icl));
    assert_eq!(ClipCloneMode::parse("words"), None);
}

#[test]
fn converted_prompt_accepts_safetensors_and_refuses_pickle_files() {
    let directory = tempfile::tempdir().unwrap();
    let prompt = directory.path().join("voice.safetensors");
    let pickle = directory.path().join("voice.pt");
    fs::write(&prompt, b"converted tensors").unwrap();
    fs::write(&pickle, b"not opened").unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();

    store.add_from_prompt("Converted", "fake", &prompt).unwrap();
    let error = store.add_from_prompt("Raw", "fake", &pickle).unwrap_err();

    assert!(error.to_string().contains("converted .safetensors"));
    assert_eq!(
        store.get("Converted").map(|narrator| &narrator.voice),
        Some(&VoiceRef::Prompt(prompt))
    );
    assert_eq!(store.narrators().len(), 1);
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
