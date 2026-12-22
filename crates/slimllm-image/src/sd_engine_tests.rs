use std::sync::Mutex;

use crate::api::{Cancel, ImageEngine, Phase, Progress, RefPicture, Request, Size, Variant};
use crate::bundle::{Catalog, ImageBundle};
use crate::error::ImageError;
use crate::plan::{Plan, Strategy};
use crate::sd_engine::{EngineSetup, SdEngine, is_out_of_memory};
use crate::server_tests::mock_path;
use crate::wire::SubmitBody;

fn setup(dir: &std::path::Path) -> EngineSetup {
    let dummy = |name: &str| dir.join(name);
    EngineSetup {
        engine_program: mock_path(),
        bundle: ImageBundle {
            generation: crate::Catalog::built_in().unwrap().generation,
            id: "test".into(),
            dir: dir.to_path_buf(),
            diffusion_model: dummy("model.gguf"),
            vae: dummy("vae.safetensors"),
            llm: dummy("llm"),
            llm_vision: None,
            lora_dir: dummy("lora"),
            lora_file: "lora.safetensors".into(),
        },
        generation: Catalog::built_in().expect("catalog").generation,
        data_dir: dir.join("data"),
        log_file: dir.join("logs").join("image-engine.log"),
        exe_dir: dir.to_path_buf(),
        cuda_dir: None,
    }
}

fn resident() -> Plan {
    Plan {
        strategy: Strategy::Resident,
        budget_mib: 0,
    }
}

fn staged() -> Plan {
    Plan {
        strategy: Strategy::Staged,
        budget_mib: 8192,
    }
}

fn request(refs: usize) -> Request {
    let size = Size {
        width: 64,
        height: 64,
    };
    Request {
        prompt: "a cat".into(),
        refs: (0..refs)
            .map(|_| RefPicture {
                png: b"\x89PNG-test".to_vec(),
                size,
            })
            .collect(),
        size,
        seed: 7,
    }
}

fn mode(value: &str) {
    // Each nextest test is its own process, so the variable is contained.
    unsafe { std::env::set_var("MOCK_SD", value) };
}

#[tokio::test]
async fn prepare_and_generate() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut engine = SdEngine::fixed(setup(dir.path()));
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("prepare");
    let seen: Mutex<Vec<Progress>> = Mutex::new(vec![]);
    let on = |p: Progress| seen.lock().expect("lock").push(p);
    let picture = engine
        .generate(&request(0), &Cancel::new(), &on)
        .await
        .expect("picture");
    assert!(picture.png.starts_with(b"\x89PNG"));
    assert_eq!(picture.size, request(0).size);
    assert!(
        seen.lock()
            .expect("lock")
            .iter()
            .any(|p| matches!(p.phase, Phase::Drawing { .. }))
    );
    let edited = engine
        .generate(&request(1), &Cancel::new(), &|_| {})
        .await
        .expect("edit");
    assert!(edited.png.starts_with(b"\x89PNG"));
    let body = SubmitBody::new(&request(1), &setup(dir.path()).generation);
    assert_eq!(body.ref_images.len(), 1);
    engine.stop().await;
}

#[tokio::test]
async fn warm_up_draws_once_and_leaves_the_engine_ready() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut engine = SdEngine::fixed(setup(dir.path()));
    assert!(engine.warm_up(&Cancel::new()).await.is_err());
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("prepare");
    engine.warm_up(&Cancel::new()).await.expect("warm up");
    engine
        .generate(&request(0), &Cancel::new(), &|_| {})
        .await
        .expect("picture");
    engine.stop().await;
}

#[tokio::test]
async fn generate_before_prepare_is_an_error() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut engine = SdEngine::fixed(setup(dir.path()));
    let out = engine.generate(&request(0), &Cancel::new(), &|_| {}).await;
    assert!(matches!(out, Err(ImageError::Engine(_))));
}

#[tokio::test]
async fn same_plan_keeps_the_process_other_plan_restarts() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut engine = SdEngine::fixed(setup(dir.path()));
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("first");
    let (first, name) = engine.child().expect("child");
    assert_eq!(name, "sd-server");
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("again");
    assert_eq!(engine.child().expect("child").0, first);
    engine
        .prepare(&staged(), Variant::Normal)
        .await
        .expect("other plan");
    assert_ne!(engine.child().expect("child").0, first);
    engine.stop().await;
}

#[tokio::test]
async fn cancel_then_generate_again() {
    mode("slow");
    let dir = tempfile::tempdir().expect("tmp");
    let mut engine = SdEngine::fixed(setup(dir.path()));
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("prepare");
    let cancel = Cancel::new();
    let out = engine
        .generate(&request(0), &cancel, &|p| {
            if matches!(p.phase, Phase::Drawing { .. }) {
                cancel.cancel();
            }
        })
        .await;
    assert!(matches!(out, Err(ImageError::Cancelled)), "{out:?}");
    let again = engine
        .generate(&request(0), &Cancel::new(), &|_| {})
        .await
        .expect("again");
    assert!(again.png.starts_with(b"\x89PNG"));
    engine.stop().await;
}

#[tokio::test]
async fn out_of_memory_is_recognised() {
    mode("oom");
    let dir = tempfile::tempdir().expect("tmp");
    let mut engine = SdEngine::fixed(setup(dir.path()));
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("prepare");
    let error = engine
        .generate(&request(0), &Cancel::new(), &|_| {})
        .await
        .expect_err("fails");
    assert!(is_out_of_memory(&error), "{error}");
    engine.stop().await;
}

#[tokio::test]
async fn engine_exit_is_stopped_unexpectedly() {
    mode("exit");
    let dir = tempfile::tempdir().expect("tmp");
    let mut engine = SdEngine::fixed(setup(dir.path()));
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("prepare");
    let error = engine
        .generate(&request(0), &Cancel::new(), &|_| {})
        .await
        .expect_err("fails");
    assert!(
        error.to_string().contains("stopped unexpectedly"),
        "{error}"
    );
    assert!(is_out_of_memory(&error));
    engine.stop().await;
}

#[test]
fn out_of_memory_texts() {
    let engine = |t: &str| ImageError::Engine(t.into());
    assert!(is_out_of_memory(&engine("CUDA out of Memory")));
    assert!(is_out_of_memory(&engine("weight preparation failed")));
    assert!(is_out_of_memory(&engine("Prompt encoding failed")));
    assert!(!is_out_of_memory(&engine("bad sampler")));
    assert!(!is_out_of_memory(&ImageError::Cancelled));
}

#[tokio::test]
async fn stop_leaves_no_process() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut engine = SdEngine::fixed(setup(dir.path()));
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("prepare");
    let (pid, _) = engine.child().expect("child");
    engine.stop().await;
    assert!(engine.child().is_none());
    assert!(
        slimllm_core::engine::process::wait_gone(&[pid], std::time::Duration::from_secs(5)).await
    );
}

#[tokio::test]
async fn setup_is_asked_at_each_process_start_not_when_the_process_is_kept() {
    let dir = tempfile::tempdir().expect("tmp");
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&asked);
    let base = setup(dir.path());
    let mut engine = SdEngine::new(Box::new(move |_, _| {
        let mut setup = base.clone();
        // The first start has the real program; later ones find it gone.
        if counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0 {
            setup.engine_program = setup.data_dir.join("no-such-program");
        }
        Ok(setup)
    }));
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("first start");
    engine
        .prepare(&resident(), Variant::Normal)
        .await
        .expect("kept");
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
    let again = engine.prepare(&staged(), Variant::Normal).await;
    assert!(again.is_err(), "the new setup was not used");
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 2);
    engine.stop().await;
}

#[tokio::test]
async fn a_setup_error_is_the_start_error() {
    let mut engine = SdEngine::new(Box::new(|_, _| Err(ImageError::NeedsEngine)));
    let out = engine.prepare(&resident(), Variant::Normal).await;
    assert!(matches!(out, Err(ImageError::NeedsEngine)));
}

#[tokio::test]
async fn another_variant_restarts_the_process_with_its_own_setup() {
    let dir = tempfile::tempdir().expect("tmp");
    let asked = std::sync::Arc::new(Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&asked);
    let base = setup(dir.path());
    let mut engine = SdEngine::new(Box::new(move |variant, _| {
        seen.lock().expect("lock").push(variant);
        Ok(base.clone())
    }));
    let mut pids = Vec::new();
    for variant in [
        Variant::Normal,
        Variant::Improve,
        Variant::Improve,
        Variant::Normal,
    ] {
        engine.prepare(&resident(), variant).await.expect("prepare");
        pids.push(engine.child().expect("child").0);
    }
    assert_ne!(pids[0], pids[1]);
    assert_eq!(pids[1], pids[2]);
    assert_ne!(pids[2], pids[3]);
    assert_eq!(
        *asked.lock().expect("lock"),
        [Variant::Normal, Variant::Improve, Variant::Normal]
    );
    engine.stop().await;
}
