use std::fs;

use slimllm_core::voice_config::VoiceConfig;
use slimllm_voice::manifest::Manifest;

use super::*;

fn config(models: &Path) -> VoiceConfig {
    VoiceConfig {
        enabled: true,
        models_dir: Some(models.to_path_buf()),
        voices_dir: Some(models.join("voices")),
        voice: "alba".into(),
        ..VoiceConfig::default()
    }
}

fn find<'a>(lines: &'a [VoiceLine], what: &str) -> &'a VoiceLine {
    lines
        .iter()
        .find(|l| l.what.contains(what))
        .unwrap_or_else(|| panic!("no line for {what}"))
}

fn built_in() -> Result<Manifest, String> {
    Manifest::built_in().map_err(|e| e.to_string())
}

#[test]
fn a_missing_models_folder_fails_clearly() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("renamed");
    let lines = voice_lines(
        &config(&missing),
        temp.path(),
        &built_in(),
        &["Mic".into()],
        &["Out".into()],
    );
    assert_eq!(find(&lines, "voice models folder").level, Level::Fail);
    for (id, _) in REQUIRED {
        let line = find(&lines, &format!("'{id}'"));
        assert_eq!(line.level, Level::Fail, "{id}");
        assert!(line.fix.contains("fetch-voice-models"));
    }
    assert_eq!(find(&lines, "voices").level, Level::Fail);
}

#[test]
fn an_empty_but_existing_folder_fails_on_every_model() {
    let temp = tempfile::tempdir().unwrap();
    let lines = voice_lines(
        &config(temp.path()),
        temp.path(),
        &built_in(),
        &["Mic".into()],
        &["Out".into()],
    );
    assert_eq!(find(&lines, "voice models folder").level, Level::Ok);
    assert!(
        lines
            .iter()
            .filter(|l| l.what.starts_with("voice model '"))
            .all(|l| l.level == Level::Fail)
    );
}

#[test]
fn a_corrupted_file_fails_and_a_good_one_passes() {
    let temp = tempfile::tempdir().unwrap();
    let manifest = Manifest::parse(
        r#"
format_version = 1
[[model]]
id = "silero-vad"
name = "Silero"
dir = "silero-vad"
role = "vad"
source = "x"
source_revision = "r"
licence = "MIT"
licence_note = "n"
gated = false
files = [ { path = "a.onnx", bytes = 5, sha256 = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824", url = "u" } ]
"#,
    )
    .unwrap();
    let folder = temp.path().join("silero-vad");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("a.onnx"), b"hello").unwrap();
    let lines = model_lines(&manifest, temp.path());
    assert_eq!(find(&lines, "'silero-vad'").level, Level::Ok);
    fs::write(folder.join("a.onnx"), b"hullo").unwrap();
    let lines = model_lines(&manifest, temp.path());
    assert_eq!(find(&lines, "'silero-vad'").level, Level::Fail);
}

#[test]
fn voices_are_counted_and_an_unknown_configured_voice_warns() {
    let temp = tempfile::tempdir().unwrap();
    let stock = temp.path().join("pocket-tts").join("embeddings");
    fs::create_dir_all(&stock).unwrap();
    fs::write(stock.join("alba.safetensors"), b"x").unwrap();
    fs::create_dir_all(temp.path().join("voices")).unwrap();
    fs::write(temp.path().join("voices").join("Ann.safetensors"), b"x").unwrap();
    let mut cfg = config(temp.path());
    let lines = voice_file_lines(&cfg, temp.path(), &temp.path().join("voices"));
    assert_eq!(find(&lines, "voices").level, Level::Ok);
    assert!(
        find(&lines, "voices")
            .detail
            .contains("1 of yours, 1 stock")
    );
    assert!(lines.iter().all(|l| l.what != "configured voice"));
    cfg.voice = "nobody".into();
    let lines = voice_file_lines(&cfg, temp.path(), &temp.path().join("voices"));
    assert_eq!(find(&lines, "configured voice").level, Level::Warn);
}

#[test]
fn devices_warn_with_the_windows_privacy_hint_when_missing() {
    let cfg = VoiceConfig::default();
    let lines = device_lines(&[], &[], &cfg);
    assert_eq!(find(&lines, "microphone").level, Level::Warn);
    assert!(find(&lines, "microphone").fix.contains("Privacy"));
    assert_eq!(find(&lines, "speakers").level, Level::Warn);
    let lines = device_lines(&["Mic".into()], &["Out".into()], &cfg);
    assert_eq!(find(&lines, "microphone").level, Level::Ok);
    let file = VoiceConfig {
        input_device: "file:x.wav".into(),
        ..VoiceConfig::default()
    };
    assert_eq!(
        find(&device_lines(&[], &["Out".into()], &file), "microphone").level,
        Level::Ok
    );
}
