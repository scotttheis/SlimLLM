use std::path::{Path, PathBuf};

use super::{AudioConfig, AudioDevice, ExportFormat};
use crate::config::Config;

#[test]
fn defaults_match_the_plan() {
    let audio = Config::default().audio;
    assert!(audio.enabled);
    assert_eq!(audio.device, AudioDevice::Gpu);
    assert!(audio.confirm_unload);
    assert_eq!(audio.ffmpeg, "");
    assert_eq!(audio.export_format, ExportFormat::Mp3);
    assert_eq!(audio.max_line_chars, 300);
    let data = Path::new("D");
    assert_eq!(
        audio.resolve_models_dir(data),
        PathBuf::from("D/audio/models")
    );
    assert_eq!(
        audio.resolve_voices_dir(data),
        PathBuf::from("D/audio/voices")
    );
    assert_eq!(
        audio.resolve_books_dir(data),
        PathBuf::from("D/audio/books")
    );
}

#[test]
fn a_file_without_audio_section_gets_defaults() {
    let config = Config::from_toml("config_version = 1\n").unwrap();
    assert_eq!(config.audio, AudioConfig::default());
}

#[test]
fn values_are_read() {
    let config = Config::from_toml(
        "config_version = 1\n[audio]\nenabled = false\nmodels_dir = \"C:/Models/Audio\"\n\
         device = \"cpu\"\nconfirm_unload = false\nffmpeg = \"C:/ff/ffmpeg.exe\"\n\
         export_format = \"m4b\"\nmax_line_chars = 200\n",
    )
    .unwrap();
    let audio = config.audio;
    assert!(!audio.enabled);
    assert_eq!(audio.models_dir, Some(PathBuf::from("C:/Models/Audio")));
    assert_eq!(audio.device, AudioDevice::Cpu);
    assert!(!audio.confirm_unload);
    assert_eq!(audio.export_format, ExportFormat::M4b);
    assert_eq!(audio.max_line_chars, 200);
    assert_eq!(
        audio.resolve_models_dir(Path::new("D")),
        PathBuf::from("C:/Models/Audio")
    );
}

#[test]
fn without_a_graphics_card_speech_runs_on_the_processor() {
    let mut audio = AudioConfig::default();
    assert_eq!(audio.run_on_with(true), AudioDevice::Gpu);
    assert_eq!(audio.run_on_with(false), AudioDevice::Cpu);
    audio.device = AudioDevice::Cpu;
    assert_eq!(audio.run_on_with(true), AudioDevice::Cpu);
}

#[test]
fn unknown_key_is_an_error() {
    let error = Config::from_toml("config_version = 1\n[audio]\nvoice = \"x\"\n").unwrap_err();
    assert!(error.to_string().contains("voice"), "{error}");
}

#[test]
fn bad_values_are_errors() {
    for bad in [
        "max_line_chars = 5",
        "max_line_chars = 5000",
        "device = \"tpu\"",
        "export_format = \"wav\"",
        "models_dir = \"\"",
        "ffmpeg = \"a\\nb\"",
    ] {
        let toml = format!("config_version = 1\n[audio]\n{bad}\n");
        assert!(Config::from_toml(&toml).is_err(), "accepted: {bad}");
    }
}

#[test]
fn the_example_config_audio_block_parses_when_uncommented() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/slimllm.example.toml");
    let text = std::fs::read_to_string(path).unwrap();
    let start = text.find("# --- Audio example start").unwrap();
    let end = text.find("# --- Audio example end").unwrap();
    let block: String = text[start..end]
        .lines()
        .skip(1)
        .filter_map(|line| line.strip_prefix("# "))
        .filter(|line| line.starts_with('[') || line.contains(" = "))
        .map(|line| format!("{line}\n"))
        .collect();
    let config = Config::from_toml(&format!("config_version = 1\n{block}"))
        .unwrap_or_else(|e| panic!("{e}\n{block}"));
    assert_eq!(
        config.audio.models_dir,
        Some(PathBuf::from(r"C:\Models\Audio"))
    );
    // Every other key shown equals the built-in default.
    let expected = AudioConfig {
        models_dir: config.audio.models_dir.clone(),
        ..AudioConfig::default()
    };
    assert_eq!(config.audio, expected);
}
