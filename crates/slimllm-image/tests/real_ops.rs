//! Real end-to-end run through the shared operations (card 19.43). `#[ignore]`: needs the GPU
//! free of other work (a free graphics card), the model folder
//! (`C:\Models\Image`), the engine (`C:\SlimLLM-test\img\sdcpp\bin\sd-server.exe`) and the golden
//! pictures (`C:\SlimLLM-test\img\golden\sdcpp`). Override with `SLIMLLM_IMAGE_MODELS`,
//! `SLIMLLM_SD_SERVER`, `SLIMLLM_GOLDEN`.
//!
//! `Images` picks a random seed, so the new picture cannot be compared with the golden file
//! directly. The test reads the seed and plan the turn recorded, makes the same picture with
//! the bare engine, and compares with that (>= 45 dB, the staged tolerance); the golden
//! prompt is the one used.
mod common;
use common::psnr;
use slimllm_core::config::Config;
use slimllm_core::engine::lease::lease_file;
use slimllm_core::paths::AppPaths;
use slimllm_image::ops_types::{SendRequest, Started, State};
use slimllm_image::sd_engine::{EngineSetup, SdEngine};
use slimllm_image::store_types::TurnStatus;
use slimllm_image::{
    Cancel, Catalog, ImageEngine, Images, Plan, Request, Size, Variant, find_bundle,
};
use std::path::PathBuf;
use std::time::Duration;

fn env_path(name: &str, default: &str) -> PathBuf {
    std::env::var_os(name).map_or_else(|| PathBuf::from(default), PathBuf::from)
}

fn golden_prompt(golden: &std::path::Path, file: &str) -> String {
    let text = std::fs::read_to_string(golden.join("manifest.tsv")).expect("manifest");
    text.lines()
        .skip(1)
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|c| c.len() > 5 && c[0] == file)
        .map(|c| c[1].trim().to_string())
        .expect("manifest row")
}

fn sd_server_running() -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq sd-server.exe", "/NH"])
        .output()
        .expect("tasklist");
    String::from_utf8_lossy(&out.stdout).contains("sd-server.exe")
}

async fn wait_done(images: &Images, started: &Started) {
    let mut rx = images.subscribe();
    let end = tokio::time::Instant::now() + Duration::from_secs(900);
    loop {
        {
            let st = rx.borrow_and_update();
            if let Some((s, status)) = &st.last
                && s == started
            {
                assert_eq!(*status, TurnStatus::Done, "turn ended {status:?}");
                return;
            }
        }
        tokio::time::timeout_at(end, rx.changed())
            .await
            .expect("timed out")
            .expect("status channel closed");
    }
}

fn picture(images: &Images, started: &Started) -> (Vec<u8>, u32, Plan, Size) {
    let conv = images.open(&started.conversation).expect("open");
    let turn = conv
        .turns
        .iter()
        .find(|t| t.id == started.turn)
        .expect("turn");
    let result = turn.result.as_ref().expect("result");
    let made = turn.made_with.as_ref().expect("made_with");
    let path = images
        .store()
        .picture_path(&conv.id, &result.file)
        .expect("path");
    let plan = Plan {
        strategy: made.strategy,
        budget_mib: made.budget_mib,
    };
    (
        std::fs::read(path).expect("png"),
        made.seed,
        plan,
        turn.size,
    )
}

fn dims(png: &[u8]) -> (u32, u32) {
    let img = image::load_from_memory(png).expect("decode");
    (img.width(), img.height())
}

#[tokio::test]
#[ignore = "needs the GPU, the model folder and sd-server"]
async fn real_ops_make_and_edit() {
    let golden = env_path("SLIMLLM_GOLDEN", r"C:\SlimLLM-test\img\golden\sdcpp");
    let program = env_path(
        "SLIMLLM_SD_SERVER",
        r"C:\SlimLLM-test\img\sdcpp\bin\sd-server.exe",
    );
    let models = env_path("SLIMLLM_IMAGE_MODELS", r"C:\Models\Image");
    let temp = tempfile::tempdir().expect("tempdir");
    let paths = AppPaths::from_roots(
        temp.path().join("config"),
        temp.path().join("data"),
        Some(temp.path().join("chat-models")),
    );
    paths.ensure_all().expect("dirs");
    let mut config = Config::default();
    config.images.models_dir = Some(models.clone());
    config.images.engine = Some(program.clone());
    let exe = std::env::current_exe().expect("exe");
    let deps = Images::real_deps(paths.clone(), config, None, Duration::ZERO, exe).expect("deps");
    let images = Images::spawn(&tokio::runtime::Handle::current(), deps);
    let ready = images.ready();
    assert!(ready.model && ready.engine, "{ready:?}");

    let size = Size {
        width: 1024,
        height: 1024,
    };
    let prompt = golden_prompt(&golden, "p1_composition.png");
    let first = images
        .send(SendRequest {
            conversation: None,
            prompt: prompt.clone(),
            attach: Vec::new(),
            base: None,
            size: Some(size),
            fresh: false,
        })
        .await
        .expect("send");
    wait_done(&images, &first).await;
    let (made, seed, plan, _) = picture(&images, &first);
    assert_eq!(dims(&made), (1024, 1024));

    let edit_prompt = golden_prompt(&golden, "e2_text_s1.png");
    let second = images
        .send(SendRequest {
            conversation: Some(first.conversation.clone()),
            prompt: edit_prompt,
            attach: Vec::new(),
            base: None,
            size: None,
            fresh: false,
        })
        .await
        .expect("send edit");
    wait_done(&images, &second).await;
    let (edited, _, _, _) = picture(&images, &second);
    assert_eq!(dims(&edited), (1024, 1024));
    assert_ne!(edited, made, "edit must differ from its input");

    // GPU hand-back: idle_release is zero, so everything is released by now.
    images.release().await.expect("release");
    let st = images.status();
    assert_eq!(st.state, State::Idle);
    assert!(!st.holds_gpu);
    assert!(!lease_file(&paths).exists(), "lease file left behind");
    assert!(!sd_server_running(), "sd-server still running");
    images.shutdown().await;

    // Reference: the bare engine, same seed and plan as the recorded turn.
    let data = temp.path().join("ref");
    std::fs::create_dir_all(&data).expect("ref dir");
    let mut engine = SdEngine::fixed(EngineSetup {
        exe_dir: program.parent().expect("exe dir").to_path_buf(),
        engine_program: program,
        bundle: find_bundle(&models).expect("bundle"),
        generation: Catalog::built_in().expect("catalog").generation,
        data_dir: data.clone(),
        log_file: data.join("engine.log"),
        cuda_dir: None,
    });
    let request = Request {
        prompt,
        refs: Vec::new(),
        size,
        seed,
    };
    let reference = async {
        engine.prepare(&plan, Variant::Normal).await?;
        engine.generate(&request, &Cancel::new(), &|_| {}).await
    }
    .await;
    engine.stop().await;
    let reference = reference.expect("reference picture");
    let db = psnr(&made, &reference.png);
    println!("Images vs bare engine (seed {seed}, {plan:?}): PSNR {db:.2} dB");
    assert!(db >= 45.0, "PSNR {db:.2} < 45");
}
