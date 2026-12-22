//! Real Improve run through the shared operations with fresh seeds (card 21.23). `#[ignore]`:
//! needs the GPU free of other work (a free graphics card), the model folder
//! (`C:\Models\Image`) with the Improve model and the engine. Override with
//! `SLIMLLM_IMAGE_MODELS`, `SLIMLLM_SD_SERVER`. The pictures are copied to
//! `C:\SlimLLM-test\build\21.23` for a person to look at.
mod common;
use common::real::{env_path, size_of};
use slimllm_core::config::Config;
use slimllm_core::engine::lease::lease_file;
use slimllm_core::paths::AppPaths;
use slimllm_image::ops_types::{SendRequest, Started, State};
use slimllm_image::store_types::{Input, Turn, TurnKind, TurnStatus};
use slimllm_image::{ImageError, Images, Size};
use std::path::{Path, PathBuf};
use std::time::Duration;

const OUT: &str = r"C:\SlimLLM-test\build\21.23";
const IMPROVE_ID: &str = "qwen-image-2.1-omni-improve";
const SIZE: Size = Size {
    width: 1024,
    height: 1024,
};

async fn wait_done(images: &Images, started: &Started) {
    let mut rx = images.subscribe();
    let end = tokio::time::Instant::now() + Duration::from_secs(900);
    loop {
        {
            let st = rx.borrow_and_update();
            if let Some((s, status)) = &st.last
                && s == started
            {
                let error = turn(images, started).error;
                assert_eq!(*status, TurnStatus::Done, "turn ended: {error:?}");
                return;
            }
        }
        tokio::time::timeout_at(end, rx.changed())
            .await
            .expect("timed out")
            .expect("status channel closed");
    }
}

fn turn(images: &Images, started: &Started) -> Turn {
    let conv = images.open(&started.conversation).expect("open");
    conv.turns
        .into_iter()
        .find(|t| t.id == started.turn)
        .expect("turn")
}

/// Copies the turn's picture to `OUT/name` and prints its line.
fn save(images: &Images, started: &Started, name: &str) {
    let turn = turn(images, started);
    let result = turn.result.as_ref().expect("result");
    let made = turn.made_with.as_ref().expect("made_with");
    let path = images
        .store()
        .picture_path(&started.conversation, &result.file)
        .expect("path");
    let png = std::fs::read(path).expect("png");
    assert_eq!(size_of(&png), SIZE, "{name}");
    std::fs::write(Path::new(OUT).join(name), png).expect("copy");
    println!(
        "{name}: {:.1} s, {:?} (budget {} MiB), seed {}",
        made.seconds, made.strategy, made.budget_mib, made.seed
    );
}

async fn make_and_improve(images: &Images, tag: &str, prompt: &str) {
    let first = images
        .send(SendRequest {
            conversation: None,
            prompt: prompt.to_string(),
            attach: Vec::new(),
            base: None,
            size: Some(SIZE),
            fresh: false,
        })
        .await
        .expect("send");
    wait_done(images, &first).await;
    save(images, &first, &format!("{tag}-original.png"));

    match images.improve_ready() {
        Ok(()) => {}
        Err(ImageError::NeedsImproveModel) => panic!(
            "NeedsImproveModel: the file should be in C:\\Models\\Image\\{IMPROVE_ID}\\ (card 21.14)"
        ),
        Err(e) => panic!("improve_ready: {e}"),
    }
    let better = images
        .improve(&first.conversation, None)
        .await
        .expect("improve");
    wait_done(images, &better).await;

    let (old, new) = (turn(images, &first), turn(images, &better));
    assert_eq!(new.kind, TurnKind::Improve);
    assert_eq!(
        new.inputs,
        vec![Input::Turn {
            turn: old.id.clone()
        }]
    );
    let old_made = old.made_with.expect("made_with");
    let new_made = new.made_with.expect("made_with");
    assert_eq!(new_made.bundle, IMPROVE_ID);
    assert_eq!(new_made.steps, 35);
    assert_ne!(new_made.seed, old_made.seed, "Improve takes a new seed");
    save(images, &better, &format!("{tag}-improved.png"));
}

#[tokio::test]
#[ignore = "21.23: needs the GPU (a free graphics card), C:\\Models\\Image with the Improve model, the engine"]
async fn real_improve_fresh_seeds() {
    let program = env_path(
        "SLIMLLM_SD_SERVER",
        r"C:\SlimLLM-test\img\sdcpp\bin\sd-server.exe",
    );
    let models = env_path("SLIMLLM_IMAGE_MODELS", r"C:\Models\Image");
    let data: PathBuf = Path::new(OUT).join("data");
    std::fs::create_dir_all(&data).expect("data dir");
    let temp = tempfile::tempdir_in(&data).expect("tempdir");
    let paths = AppPaths::from_roots(
        temp.path().join("config"),
        temp.path().join("data"),
        Some(temp.path().join("chat-models")),
    );
    paths.ensure_all().expect("dirs");
    let mut config = Config::default();
    config.images.models_dir = Some(models);
    config.images.engine = Some(program);
    let exe = std::env::current_exe().expect("exe");
    let deps = Images::real_deps(paths.clone(), config, None, Duration::ZERO, exe).expect("deps");
    let images = Images::spawn(&tokio::runtime::Handle::current(), deps);
    let ready = images.ready();
    assert!(ready.model && ready.engine, "{ready:?}");

    make_and_improve(
        &images,
        "P2",
        "Close-up portrait of an elderly woman with freckles and silver hair, soft window light.",
    )
    .await;
    make_and_improve(
        &images,
        "P3",
        r#"A bakery shop window with a hand-painted sign that says "FRESH BREAD"."#,
    )
    .await;

    images.release().await.expect("release");
    let st = images.status();
    assert_eq!(st.state, State::Idle);
    assert!(!st.holds_gpu);
    assert!(!lease_file(&paths).exists(), "lease file left behind");
    images.shutdown().await;
}
