use super::*;
use crate::engines::qwen_base_cache::{read_cached, write_cached};
use crate::engines::qwen_clone::IclPrompt;

#[test]
fn base_folder_is_told_from_config() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!is_base_folder(dir.path()));
    std::fs::write(
        dir.path().join("config.json"),
        r#"{"tts_model_type":"custom_voice"}"#,
    )
    .unwrap();
    assert!(!is_base_folder(dir.path()));
    std::fs::write(
        dir.path().join("config.json"),
        r#"{"tts_model_type":"base"}"#,
    )
    .unwrap();
    assert!(is_base_folder(dir.path()));
}

#[test]
fn cache_round_trips_both_kinds() {
    let dir = tempfile::tempdir().unwrap();
    let xvec = ClonePrompt {
        speaker: vec![0.5, -1.0],
        icl: None,
        message: Some("voice only".into()),
    };
    write_cached(dir.path(), "a", &xvec);
    assert_eq!(read_cached(dir.path(), "a"), Some(xvec));
    let icl = ClonePrompt {
        speaker: vec![1.0],
        icl: Some(IclPrompt {
            codes: vec![[7; 16], [9; 16]],
            ref_text: "hello".into(),
        }),
        message: None,
    };
    write_cached(dir.path(), "b", &icl);
    assert_eq!(read_cached(dir.path(), "b"), Some(icl));
}

#[test]
fn damaged_or_missing_cache_is_not_cached() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(read_cached(dir.path(), "none"), None);
    std::fs::write(dir.path().join("bad.json"), "{nope").unwrap();
    assert_eq!(read_cached(dir.path(), "bad"), None);
    // A file from before format_version existed (or a later version) is recomputed.
    std::fs::write(
        dir.path().join("old.json"),
        r#"{"speaker":[1.0],"codes":null,"ref_text":null,"message":null}"#,
    )
    .unwrap();
    assert_eq!(read_cached(dir.path(), "old"), None);
}

#[test]
fn weights_stamp_changes_with_the_weights() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(weights_stamp(dir.path()), "");
    std::fs::write(dir.path().join("model.safetensors"), b"abc").unwrap();
    let first = weights_stamp(dir.path());
    assert!(first.starts_with("3-"), "{first}");
    std::fs::write(dir.path().join("model.safetensors"), b"abcd").unwrap();
    assert_ne!(weights_stamp(dir.path()), first);
}

#[test]
#[ignore = "needs the real model files"]
fn a_clip_narrator_speaks_and_the_cache_is_reused() {
    let model_dir = std::path::PathBuf::from("C:/Models/Audio/Qwen3-TTS-0.6B-Base");
    let cache = tempfile::tempdir().unwrap();
    let mut engine = load(&model_dir, Device::Gpu, Some(cache.path().to_path_buf())).unwrap();
    assert!(engine.info().can_clone);
    let wav = std::fs::read_dir("C:/Voices")
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "wav"))
        .expect("a wav in Voices");
    let voice = VoiceRef::Clip {
        wav,
        transcript: None,
    };
    let req = SpeakRequest {
        text: "The old lighthouse keeper climbed the stairs.",
        voice: &voice,
        speed: 1.0,
        style: None,
        seed: None,
    };
    let mut samples = 0;
    engine
        .synthesize(&req, &Cancel::new(), &mut |chunk| samples += chunk.len())
        .unwrap();
    assert!(samples > 24_000, "got {samples} samples");
    assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 1);
    let again = engine.synthesize(&req, &Cancel::new(), &mut |_| {});
    assert!(again.is_ok());
    assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 1);
}
