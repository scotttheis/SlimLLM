use std::sync::Arc;
use std::time::Duration;

use slimllm_core::engine::lease;
use slimllm_core::paths::AppPaths;

use crate::bundle::ImageBundle;
use crate::error::ImageError;
use crate::fakes::{FakeEngine, FakeGpu, FakeHost, FakeProbe, ManualClock};
use crate::ops::Images;
use crate::ops_types::{SendRequest, State};
use crate::plan::Memory;
use crate::store_types::{Turn, TurnStatus};
use crate::worker_types::{CudaCheck, ImageDeps};

pub(crate) struct Setup {
    pub(crate) _dir: tempfile::TempDir,
    pub(crate) images: Images,
    pub(crate) paths: AppPaths,
    pub(crate) probe: Arc<FakeProbe>,
    /// Flip to "delete" the Improve model.
    pub(crate) improve_there: Arc<std::sync::atomic::AtomicBool>,
}

fn fake_bundle(dir: &std::path::Path) -> crate::error::Result<ImageBundle> {
    Ok(ImageBundle {
        generation: crate::Catalog::built_in().unwrap().generation,
        id: "fake".into(),
        dir: dir.to_path_buf(),
        diffusion_model: dir.join("d"),
        vae: dir.join("v"),
        llm: dir.join("l"),
        llm_vision: None,
        lora_dir: dir.to_path_buf(),
        lora_file: String::new(),
    })
}

pub(crate) fn setup(engine: FakeEngine, installed: bool) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("models");
    let paths = AppPaths::from_roots(
        dir.path().join("config"),
        dir.path().join("data"),
        Some(models.clone()),
    );
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    let cuda_ok: CudaCheck = Arc::new(move || {
        if installed {
            Ok(())
        } else {
            Err("cublas".into())
        }
    });
    let probe = Arc::new(FakeProbe::new(Memory {
        vram_total_mib: 24000,
        vram_free_mib: 23500,
        ram_free_mib: 32000,
    }));
    let improve_there = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let improve_finder: crate::worker_types::BundleFinder = {
        let there = Arc::clone(&improve_there);
        let dir = models.clone();
        Arc::new(move || {
            if there.load(std::sync::atomic::Ordering::SeqCst) {
                fake_bundle(&dir)
            } else {
                Err(crate::error::ImageError::NeedsImproveModel)
            }
        })
    };
    let deps = ImageDeps {
        paths: paths.clone(),
        config: slimllm_core::config::Config::default(),
        engine: Box::new(engine),
        memory: probe.clone(),
        host: Arc::new(FakeHost::new(true, &["chat-model"])),
        gpu: Arc::new(FakeGpu(Some(1000))),
        clock: Arc::new(ManualClock::default()),
        idle_release: Duration::from_secs(300),
        bundle_models_dir: models.clone(),
        engine_program: Arc::new(move || installed.then(|| "sd-server".into())),
        cuda_ok,
        improve_finder,
        upscaler: Arc::new(crate::upscale::FakeUpscaler),
    };
    let rt = tokio::runtime::Handle::current();
    let images = if installed {
        Images::spawn_with(&rt, deps, Arc::new(move || fake_bundle(&models)))
    } else {
        Images::spawn(&rt, deps)
    };
    Setup {
        _dir: dir,
        images,
        paths,
        probe,
        improve_there,
    }
}

pub(crate) fn send(prompt: &str) -> SendRequest {
    SendRequest {
        conversation: None,
        prompt: prompt.into(),
        attach: vec![],
        base: None,
        size: None,
        fresh: false,
    }
}

pub(crate) async fn idle(images: &Images) {
    let mut rx = images.subscribe();
    tokio::time::timeout(
        Duration::from_secs(20),
        rx.wait_for(|s| s.state == State::Idle && s.last.is_some()),
    )
    .await
    .unwrap()
    .unwrap();
}

fn turn(images: &Images, conversation: &str, id: &str) -> Turn {
    let c = images.store().open(conversation, &|_| true, true).unwrap();
    c.turns.into_iter().find(|t| t.id == id).unwrap()
}

pub(crate) fn slow() -> FakeEngine {
    FakeEngine::new().step_delay(Duration::from_millis(100))
}

#[tokio::test]
async fn ops_create_then_edit_then_retry() {
    let s = setup(FakeEngine::new(), true);
    let first = s.images.send(send("a fox")).await.unwrap();
    idle(&s.images).await;
    assert_eq!(
        turn(&s.images, &first.conversation, &first.turn).status,
        TurnStatus::Done
    );
    let mut edit = send("make it blue");
    edit.conversation = Some(first.conversation.clone());
    let second = s.images.send(edit).await.unwrap();
    assert_eq!(second.conversation, first.conversation);
    let mut rx = s.images.subscribe();
    rx.wait_for(|st| st.state == State::Idle && st.last.as_ref().is_some_and(|l| l.0 == second))
        .await
        .unwrap();
    assert_eq!(
        turn(&s.images, &second.conversation, &second.turn).status,
        TurnStatus::Done
    );
    let replaced = turn(&s.images, &second.conversation, &second.turn);
    let again = s
        .images
        .retry(&second.conversation, &second.turn)
        .await
        .unwrap();
    assert_ne!(again.turn, second.turn);
    rx.wait_for(|st| st.state == State::Idle && st.last.as_ref().is_some_and(|l| l.0 == again))
        .await
        .unwrap();
    let new = turn(&s.images, &again.conversation, &again.turn);
    assert_eq!(new.status, TurnStatus::Done);
    assert_ne!(
        replaced.made_with.unwrap().seed,
        new.made_with.unwrap().seed,
        "retry uses another seed"
    );
}

#[tokio::test]
async fn ops_stop_ends_stopped() {
    let s = setup(slow(), true);
    let started = s.images.send(send("slow")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    s.images.stop();
    idle(&s.images).await;
    assert_eq!(
        turn(&s.images, &started.conversation, &started.turn).status,
        TurnStatus::Stopped
    );
}

#[tokio::test]
async fn ops_send_while_working_is_busy_and_delete_refused() {
    let s = setup(slow(), true);
    let started = s.images.send(send("one")).await.unwrap();
    assert!(matches!(
        s.images.send(send("two")).await,
        Err(ImageError::Busy)
    ));
    assert!(s.images.delete(&started.conversation).is_err());
    let open = s.images.open(&started.conversation).unwrap();
    assert_eq!(open.turns[0].status, TurnStatus::Running);
    idle(&s.images).await;
    s.images.delete(&started.conversation).unwrap();
    assert!(s.images.open(&started.conversation).is_err());
}

#[tokio::test]
async fn ops_release_gives_the_lease_back() {
    let s = setup(FakeEngine::new(), true);
    s.images.send(send("x")).await.unwrap();
    idle(&s.images).await;
    assert!(s.images.status().holds_gpu);
    s.images.release().await.unwrap();
    assert!(!s.images.status().holds_gpu);
    assert!(lease::read_lease(&s.paths).is_none());
}

#[tokio::test]
async fn ops_ready_in_an_empty_folder() {
    let s = setup(FakeEngine::new(), false);
    let ready = s.images.ready();
    assert!(!ready.model && !ready.engine && !ready.cuda, "{ready:?}");
    let s = setup(FakeEngine::new(), true);
    let ready = s.images.ready();
    assert!(ready.model && ready.engine && ready.cuda, "{ready:?}");
}

#[tokio::test]
async fn ops_shutdown_ends_the_task() {
    let s = setup(FakeEngine::new(), true);
    let Setup { images, _dir, .. } = s;
    let probe = images.subscribe();
    images.shutdown().await;
    // The worker is gone: nobody is left to change the status.
    assert!(probe.has_changed().is_err());
}

fn install_model(dir: &std::path::Path) {
    let catalog = crate::bundle::Catalog::built_in().unwrap();
    for part in &catalog.parts {
        let file = dir.join(&catalog.id).join(&part.path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::File::create(file)
            .unwrap()
            .set_len(part.bytes)
            .unwrap();
    }
}

#[tokio::test]
async fn ops_ready_follows_a_model_installed_later() {
    let s = setup(FakeEngine::new(), false);
    assert!(!s.images.ready().model);
    // The download folder is `<models folder>/Image`.
    install_model(&s.paths.models_dir().join("Image"));
    assert!(s.images.ready().model);
}

#[tokio::test]
async fn ops_ready_follows_an_engine_installed_later() {
    let s = setup(FakeEngine::new(), true);
    let there = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = Arc::clone(&there);
    let deps = ImageDeps {
        paths: s.paths.clone(),
        config: slimllm_core::config::Config::default(),
        engine: Box::new(FakeEngine::new()),
        memory: Arc::new(FakeProbe::new(Memory {
            vram_total_mib: 24000,
            vram_free_mib: 23500,
            ram_free_mib: 32000,
        })),
        host: Arc::new(FakeHost::new(true, &["chat-model"])),
        gpu: Arc::new(FakeGpu(Some(1000))),
        clock: Arc::new(ManualClock::default()),
        idle_release: Duration::from_secs(300),
        bundle_models_dir: s.paths.models_dir().join("Image"),
        engine_program: Arc::new(move || {
            seen.load(std::sync::atomic::Ordering::SeqCst)
                .then(|| "sd-server".into())
        }),
        cuda_ok: Arc::new(|| Ok(())),
        improve_finder: Arc::new(|| Err(crate::error::ImageError::NeedsImproveModel)),
        upscaler: Arc::new(crate::upscale::FakeUpscaler),
    };
    let images = Images::spawn(&tokio::runtime::Handle::current(), deps);
    assert!(!images.ready().engine);
    there.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(images.ready().engine);
}
