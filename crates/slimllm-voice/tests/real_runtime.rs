//! Real-engine check for task 8.27: the runtime with Silero and Moonshine listening to a WAV
//! clip as the microphone. Ignored by default. Run with
//! `SLIMLLM_VOICE_MODELS=C:/Models/Voice SLIMLLM_VOICE_CLIP=<16k wav> cargo test --release -p slimllm-voice --test real_runtime -- --ignored`.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use slimllm_core::voice_config::VoiceConfig;
use slimllm_voice::engines::RealFactory;
use slimllm_voice::runtime::{VoiceEvent, VoiceRuntime, VoiceState};
use slimllm_voice::settings::VoiceSettings;

#[test]
#[ignore = "needs the voice models and a clip"]
fn the_runtime_hears_a_clip_and_stops_cleanly() {
    let models = std::env::var("SLIMLLM_VOICE_MODELS").expect("set SLIMLLM_VOICE_MODELS");
    let clip = std::env::var("SLIMLLM_VOICE_CLIP").expect("set SLIMLLM_VOICE_CLIP");
    let config = VoiceConfig {
        models_dir: Some(models.into()),
        input_device: format!("file:{clip}"),
        ..VoiceConfig::default()
    };
    let settings = VoiceSettings {
        on: true,
        listen: true,
        speak: false,
        voice: String::new(),
        auto_send: true,
    };
    let (tx, rx) = mpsc::channel();
    let runtime = VoiceRuntime::start(
        config,
        settings,
        Arc::new(RealFactory::new(std::env::temp_dir())),
        tx,
        Box::new(|| {}),
    );
    let start = Instant::now();
    let mut heard = None;
    while heard.is_none() && start.elapsed() < Duration::from_secs(60) {
        if let Ok(VoiceEvent::Transcript(text)) = rx.recv_timeout(Duration::from_millis(200)) {
            heard = Some(text);
        }
    }
    let heard = heard.expect("no transcript within 60 s");
    eprintln!("heard: {heard}");
    assert!(heard.to_lowercase().contains("quick brown fox"), "{heard}");
    let began = Instant::now();
    runtime.stop();
    assert!(began.elapsed() < Duration::from_secs(2));
    let _ = VoiceState::Off;
}
