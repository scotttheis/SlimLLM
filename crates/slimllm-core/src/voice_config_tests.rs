use super::*;

fn parse(text: &str) -> std::result::Result<VoiceConfig, toml::de::Error> {
    toml::from_str(text)
}

#[test]
fn defaults_are_valid_and_voice_is_off() {
    let config = VoiceConfig::default();
    config.validate().expect("defaults validate");
    assert!(!config.enabled);
    assert_eq!(config.silence_ms, 700);
    assert_eq!(config.max_speak_chars, 4000);
    assert_eq!(config.voice, "alba");
}

#[test]
fn an_empty_section_gives_the_defaults() {
    assert_eq!(parse("").expect("parses"), VoiceConfig::default());
}

#[test]
fn an_unknown_key_is_an_error() {
    let error = parse("silense_ms = 5").expect_err("typo rejected");
    assert!(error.to_string().contains("silense_ms"), "{error}");
}

#[test]
fn out_of_range_values_name_the_key() {
    for (text, key) in [
        ("tts_threads = 0", "tts_threads"),
        ("silence_ms = 10", "silence_ms"),
        ("max_utterance_secs = 600", "max_utterance_secs"),
        ("vad_threshold = 1.5", "vad_threshold"),
        ("max_speak_chars = 5", "max_speak_chars"),
        ("voice = \"a/b\"", "voice"),
        ("input_device = \"file:\"", "input_device"),
        ("models_dir = \"\"", "models_dir"),
    ] {
        let config = parse(text).expect("parses");
        let error = config.validate().expect_err(text).to_string();
        assert!(error.contains(key), "{text}: {error}");
    }
}

#[test]
fn input_device_can_be_a_wav_file() {
    let config = parse("input_device = \"file:C:/clips/a.wav\"").expect("parses");
    config.validate().expect("valid");
    assert_eq!(config.input_file(), Some("C:/clips/a.wav"));
    assert_eq!(VoiceConfig::default().input_file(), None);
}

#[test]
fn folders_default_under_the_data_dir() {
    let config = VoiceConfig::default();
    let data = Path::new("D");
    assert_eq!(
        config.resolve_models_dir(data),
        data.join("voice").join("models")
    );
    assert_eq!(
        config.resolve_voices_dir(data),
        data.join("voice").join("voices")
    );
    let set = parse("models_dir = \"M\"").expect("parses");
    assert_eq!(set.resolve_models_dir(data), PathBuf::from("M"));
}

#[test]
fn voice_lives_in_the_main_config_and_bad_values_fail_loading() {
    use crate::config::Config;
    let config = Config::from_toml("config_version = 1\n[voice]\nenabled = true\n").expect("loads");
    assert!(config.voice.enabled);
    assert!(!Config::default().voice.enabled);
    for bad in ["tts_threads = 0", "bogus = 1", "voice = \"\""] {
        let toml = format!("config_version = 1\n[voice]\n{bad}\n");
        assert!(Config::from_toml(&toml).is_err(), "accepted: {bad}");
    }
}

#[test]
fn the_example_config_voice_block_parses_when_uncommented() {
    use crate::config::Config;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/slimllm.example.toml");
    let text = std::fs::read_to_string(path).expect("example file");
    let start = text
        .find("# --- Voice example start")
        .expect("start marker");
    let end = text.find("# --- Voice example end").expect("end marker");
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
        config.voice.models_dir,
        Some(PathBuf::from(r"C:\Models\Voice"))
    );
    let expected = VoiceConfig {
        models_dir: config.voice.models_dir.clone(),
        ..VoiceConfig::default()
    };
    assert_eq!(config.voice, expected);
}
