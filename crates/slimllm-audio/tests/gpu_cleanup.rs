//! Opt-in check: run alone on an idle GPU with local model and reference-clip paths.

use std::time::{Duration, Instant};

use slimllm_audio::engines::RealFactory;
use slimllm_audio::lease::{GpuProbe, NvidiaSmi, VRAM_SLACK_MB};
use slimllm_audio::{AudioConfig, Cancel, Device, EngineFactory, SpeakRequest, VoiceRef};

#[test]
#[ignore = "needs CUDA, local weights and SLIMLLM_TEST_AUDIO_MODELS / SLIMLLM_TEST_CLIP"]
fn dropping_a_speech_model_returns_gpu_memory_before_process_exit() {
    let config = AudioConfig {
        models_dir: Some(
            std::env::var_os("SLIMLLM_TEST_AUDIO_MODELS")
                .unwrap()
                .into(),
        ),
        ..AudioConfig::default()
    };
    let voice = VoiceRef::Clip {
        wav: std::env::var_os("SLIMLLM_TEST_CLIP").unwrap().into(),
        transcript: None,
    };
    let baseline = NvidiaSmi.used_mb().unwrap();
    let factory = RealFactory::new(std::env::temp_dir());
    let model = factory
        .installed(&config)
        .into_iter()
        .find(|model| model.engine == "vibevoice")
        .unwrap();
    let mut engine = factory.load(&model, Device::Gpu).unwrap();
    engine
        .synthesize(
            &SpeakRequest {
                text: "Audio cleanup test.",
                voice: &voice,
                speed: 1.0,
                style: None,
                seed: Some(1),
            },
            &Cancel::new(),
            &mut |_| {},
        )
        .unwrap();
    eprintln!("baseline={baseline}, loaded={:?}", NvidiaSmi.used_mb());
    let started = Instant::now();
    drop(engine);
    loop {
        let used = NvidiaSmi.used_mb().unwrap();
        if used <= baseline + VRAM_SLACK_MB {
            eprintln!("released={used} MiB in {:?}", started.elapsed());
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "GPU still holds {used} MiB after model drop (baseline {baseline})"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}
