//! Task 9.4's real test: the user's own server and GPU. Ignored by default.
//! Run: `SLIMLLM_REAL_MODEL=Qwen3.8-27B-Q4_K_M cargo test -p slimllm-cli --test lease_real \
//! -- --ignored --nocapture`. It loads the model in the running router, takes the GPU
//! (stops the server), gives it back (starts the server again) and prints VRAM at each step.
#![cfg(feature = "audio")]

use std::time::{Duration, Instant};

use slimllm_audio::lease::{self, GpuProbe, NvidiaSmi, SlimHost, TokioClock};
use slimllm_core::config::Config;
use slimllm_core::engine::control;
use slimllm_core::paths::AppPaths;

#[tokio::test]
#[ignore = "uses the real server and GPU"]
async fn take_and_give_back_with_a_loaded_model() {
    let model = std::env::var("SLIMLLM_REAL_MODEL").expect("set SLIMLLM_REAL_MODEL");
    let config = Config::load(None).unwrap();
    let paths = AppPaths::resolve(&config).unwrap();
    let exe = std::path::PathBuf::from(env!("CARGO_BIN_EXE_slimllm"));
    let host = SlimHost {
        config,
        config_path: None,
        paths: paths.clone(),
        exe,
    };
    let say = |step: &str| println!("VRAM {step}: {:?} MiB", NvidiaSmi.used_mb());

    say("idle (server up, nothing loaded)");
    let status = control::status(&paths).await.unwrap();
    assert!(status.running, "the server must be running for this test");
    let base = status.api_url.unwrap().trim_end_matches("/v1").to_string();
    let router =
        slimllm_core::engine::RouterClient::new(base, slimllm_core::engine::first_api_key(&paths))
            .unwrap();
    router.load(&model).await.unwrap();
    let started = Instant::now();
    while !control::status(&paths)
        .await
        .unwrap()
        .active_models
        .iter()
        .any(|m| m.id == model && m.status.as_deref() == Some("loaded"))
    {
        assert!(
            started.elapsed() < Duration::from_secs(300),
            "model never loaded"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    say("model loaded");

    let t = Instant::now();
    let taken = lease::take_gpu(&host, &NvidiaSmi, &paths, "real-test")
        .await
        .unwrap();
    println!(
        "take took {:?}; previous models {:?}; VRAM before {:?}, free after stop {:?}",
        t.elapsed(),
        taken.previous_models,
        taken.vram_before_mb,
        taken.vram_free_mb
    );
    assert!(taken.previous_models.contains(&model));
    let refused = control::start(
        &Config::load(None).unwrap(),
        None,
        &paths,
        std::path::Path::new(env!("CARGO_BIN_EXE_slimllm")),
    )
    .await
    .unwrap_err()
    .to_string();
    println!("start while held: {refused}");
    assert!(refused.contains("GPU held by Audio"));

    let t = Instant::now();
    let report = lease::give_back(taken, &host, &NvidiaSmi, &TokioClock, &paths)
        .await
        .unwrap();
    println!(
        "give back took {:?} (VRAM wait {:?}); VRAM after {:?}; engine restarted {}",
        t.elapsed(),
        report.waited,
        report.vram_after_mb,
        report.engine_restarted
    );
    say("server up again");
    assert!(control::status(&paths).await.unwrap().running);
}
