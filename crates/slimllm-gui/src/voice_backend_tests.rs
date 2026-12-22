use std::sync::Arc;

use slimllm_voice::fakes::FakeFactory;

use crate::state::GuiState;

use super::{VoiceBackend, VoiceOptions};

#[test]
fn gui_voice_is_available_when_the_config_switch_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let options = VoiceOptions {
        config: slimllm_core::voice_config::VoiceConfig::default(),
        data_dir: dir.path().to_path_buf(),
        install_dir: dir.path().to_path_buf(),
        factory: Arc::new(FakeFactory::new()),
        config_path: None,
        encoder: Arc::new(|_: &std::path::Path| Err("no encoder in this test".into())),
    };
    assert!(!options.config.enabled);
    let backend = VoiceBackend::new(options, Arc::new(|| {}));
    let mut state = GuiState::new(slimllm_core::client::ClientSettings {
        base_url: "http://localhost".into(),
        api_key: None,
        model: None,
    });

    backend.setup_state(&mut state);

    assert!(state.voice.available);
    assert!(!state.voice.is_on());
}

#[test]
fn the_folder_is_saved_and_its_recordings_become_voices() {
    struct Writes;
    impl slimllm_voice::prepare::VoiceEncoder for Writes {
        fn encode_to_file(
            &mut self,
            _: &[f32],
            out: &std::path::Path,
        ) -> slimllm_voice::error::Result<()> {
            std::fs::write(out, b"voice").map_err(|source| slimllm_voice::error::VoiceError::Io {
                path: out.to_path_buf(),
                source,
            })
        }
    }

    let dir = tempfile::tempdir().expect("temp dir");
    let clips = dir.path().join("my samples");
    std::fs::create_dir(&clips).expect("clips folder");
    let tone = vec![0.1_f32; 24_000 * 4];
    slimllm_sound::wav::write_wav(&clips.join("Me.wav"), 24_000, &tone).expect("wav");
    let config_path = dir.path().join("slimllm.toml");
    let options = VoiceOptions {
        config: slimllm_core::voice_config::VoiceConfig::default(),
        data_dir: dir.path().to_path_buf(),
        install_dir: dir.path().to_path_buf(),
        factory: Arc::new(FakeFactory::new()),
        config_path: Some(config_path.clone()),
        encoder: Arc::new(|_: &std::path::Path| Ok(Box::new(Writes) as Box<_>)),
    };
    let mut backend = VoiceBackend::new(options, Arc::new(|| {}));
    let mut state = GuiState::new(slimllm_core::client::ClientSettings {
        base_url: "http://localhost".into(),
        api_key: None,
        model: None,
    });

    backend.use_folder(&mut state, clips);
    for _ in 0..500 {
        backend.poll(&mut state);
        if !state.voice.adding {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    assert_eq!(state.voice.folder_note, "1 voice added, 0 already there.");
    assert!(state.voice.voices.contains(&"Me".to_string()));
    let saved = std::fs::read_to_string(config_path).expect("config written");
    assert!(saved.contains("clips_dir"), "{saved}");
}

#[test]
fn ready_made_voices_are_added_without_the_cloning_model() {
    let dir = tempfile::tempdir().expect("temp dir");
    let mine = dir.path().join("mine");
    std::fs::create_dir(&mine).expect("folder");
    std::fs::write(mine.join("Ready.safetensors"), b"voice").expect("voice file");
    let options = VoiceOptions {
        config: slimllm_core::voice_config::VoiceConfig::default(),
        data_dir: dir.path().to_path_buf(),
        install_dir: dir.path().to_path_buf(),
        factory: Arc::new(FakeFactory::new()),
        config_path: None,
        encoder: Arc::new(|_: &std::path::Path| Err("no model".into())),
    };
    let mut backend = VoiceBackend::new(options, Arc::new(|| {}));
    let mut state = GuiState::new(slimllm_core::client::ClientSettings {
        base_url: "http://localhost".into(),
        api_key: None,
        model: None,
    });

    backend.use_folder(&mut state, mine);
    for _ in 0..500 {
        backend.poll(&mut state);
        if !state.voice.adding {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    assert_eq!(state.voice.folder_note, "1 voice added, 0 already there.");
    assert!(state.voice.voices.contains(&"Ready".to_string()));
}
