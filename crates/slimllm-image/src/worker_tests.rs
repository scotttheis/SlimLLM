use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use slimllm_core::engine::lease::{self, Lease, Owner};
use slimllm_core::paths::AppPaths;

use crate::api::{Cancel, Progress};
use crate::bundle::ImageBundle;
use crate::error::ImageError;
use crate::fakes::{Call, FakeEngine, FakeGpu, FakeHost, FakeProbe, ManualClock};
use crate::ops_types::{SendRequest, State};
use crate::plan::Memory;
use crate::store_types::TurnStatus;
use crate::worker::spawn_with;
use crate::worker_types::{BundleFinder, CudaCheck, ImageDeps, ProgramFinder, WorkerHandle};

pub(crate) struct Rig {
    pub dir: tempfile::TempDir,
    pub handle: WorkerHandle,
    pub calls: Arc<Mutex<Vec<Call>>>,
    pub host: Arc<Mutex<Vec<String>>>,
    pub paths: AppPaths,
    pub clock: Arc<ManualClock>,
    pub probe: Arc<FakeProbe>,
    /// Flip to "install" the model or the engine program while the worker runs.
    pub model_there: Arc<AtomicBool>,
    pub engine_there: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct Opts {
    pub idle: Option<Duration>,
    pub engine: Option<FakeEngine>,
    pub no_engine_program: bool,
    pub no_bundle: bool,
    pub cuda_missing: Option<String>,
}

pub(crate) fn rig(opts: Opts) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("models");
    let paths = AppPaths::from_roots(
        dir.path().join("config"),
        dir.path().join("data"),
        Some(models.clone()),
    );
    let engine = opts.engine.unwrap_or_default();
    let calls = engine.calls();
    let clock = Arc::new(ManualClock::default());
    let probe = Arc::new(FakeProbe::new(Memory {
        vram_total_mib: 24000,
        vram_free_mib: 23500,
        ram_free_mib: 32000,
    }));
    let host = FakeHost::new(true, &["chat-model"]);
    let host_calls = host.calls();
    let missing = opts.cuda_missing;
    let cuda_ok: CudaCheck = Arc::new(move || missing.clone().map_or(Ok(()), Err));
    let model_there = Arc::new(AtomicBool::new(!opts.no_bundle));
    let engine_there = Arc::new(AtomicBool::new(!opts.no_engine_program));
    let engine_program: ProgramFinder = {
        let there = Arc::clone(&engine_there);
        Arc::new(move || there.load(Ordering::SeqCst).then(|| "sd-server".into()))
    };
    let find: BundleFinder = {
        let there = Arc::clone(&model_there);
        let bundle_dir = models.clone();
        Arc::new(move || {
            if there.load(Ordering::SeqCst) {
                fake_bundle(&bundle_dir)
            } else {
                Err(ImageError::NeedsModel)
            }
        })
    };
    let deps = ImageDeps {
        paths: paths.clone(),
        config: slimllm_core::config::Config::default(),
        engine: Box::new(engine),
        memory: probe.clone(),
        host: Arc::new(host),
        gpu: Arc::new(FakeGpu(Some(1000))),
        clock: clock.clone(),
        idle_release: opts.idle.unwrap_or(Duration::from_secs(300)),
        bundle_models_dir: models.clone(),
        engine_program,
        cuda_ok,
        improve_finder: Arc::clone(&find),
        upscaler: Arc::new(crate::upscale::FakeUpscaler),
    };
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    let handle = spawn_with(&tokio::runtime::Handle::current(), deps, find);
    Rig {
        dir,
        handle,
        calls,
        host: host_calls,
        paths,
        clock,
        probe,
        model_there,
        engine_there,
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

pub(crate) async fn finished(rig: &Rig) {
    let mut rx = rig.handle.status.clone();
    tokio::time::timeout(
        Duration::from_secs(20),
        rx.wait_for(|s| s.state == State::Idle && s.last.is_some()),
    )
    .await
    .unwrap()
    .unwrap();
}

pub(crate) fn turn_of(rig: &Rig, s: &crate::ops_types::Started) -> crate::store_types::Turn {
    let c = rig
        .handle
        .store
        .open(&s.conversation, &|_| true, true)
        .unwrap();
    c.turns.into_iter().find(|t| t.id == s.turn).unwrap()
}

#[tokio::test]
async fn worker_creates_a_picture() {
    let rig = rig(Opts::default());
    let started = rig.handle.send(send("a red fox")).await.unwrap();
    finished(&rig).await;
    let turn = turn_of(&rig, &started);
    assert_eq!(turn.status, TurnStatus::Done);
    let result = turn.result.unwrap();
    let path = rig
        .handle
        .store
        .picture_path(&started.conversation, &result.file)
        .unwrap();
    assert!(path.is_file());
    let steps = crate::Catalog::built_in().unwrap().generation.steps;
    assert_eq!(turn.made_with.unwrap().steps, steps);
    let status = rig.handle.status.borrow().clone();
    assert_eq!(status.state, State::Idle);
    assert_eq!(status.last.unwrap().1, TurnStatus::Done);
    assert!(status.holds_gpu);
    let held = lease::read_lease(&rig.paths).unwrap();
    assert_eq!(held.owner, "images");
    assert_eq!(held.child_pid, Some(4242));
    let host = rig.host.lock().unwrap().clone();
    assert_eq!(host, ["unload chat-model", "stop_engine"]);
    assert!(matches!(rig.calls.lock().unwrap()[0], Call::Prepare(..)));
    let _ = &rig.dir;
}

#[tokio::test]
async fn worker_second_send_is_busy() {
    let engine = FakeEngine::new().step_delay(Duration::from_millis(50));
    let rig = rig(Opts {
        engine: Some(engine),
        ..Opts::default()
    });
    rig.handle.send(send("one")).await.unwrap();
    let second = rig.handle.send(send("two")).await;
    assert!(matches!(second, Err(ImageError::Busy)));
    finished(&rig).await;
}

#[tokio::test]
async fn worker_stop_ends_the_turn_stopped() {
    let engine = FakeEngine::new().step_delay(Duration::from_millis(100));
    let rig = rig(Opts {
        engine: Some(engine),
        ..Opts::default()
    });
    let started = rig.handle.send(send("slow")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    rig.handle.stop();
    finished(&rig).await;
    assert_eq!(turn_of(&rig, &started).status, TurnStatus::Stopped);
}

#[tokio::test]
async fn worker_gpu_busy_when_audio_holds_it() {
    let rig = rig(Opts::default());
    lease::claim_lease(&rig.paths, &Lease::new(Owner::Audio, "voice")).unwrap();
    let started = rig.handle.send(send("hello")).await.unwrap();
    finished(&rig).await;
    let turn = turn_of(&rig, &started);
    assert_eq!(turn.status, TurnStatus::Failed);
    let text = turn.error.unwrap();
    assert!(text.contains("Audio"), "{text}");
    assert!(rig.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn worker_needs_checks_come_first() {
    let cases = [
        (
            Opts {
                no_engine_program: true,
                ..Opts::default()
            },
            "The image engine is not installed yet.",
        ),
        (
            Opts {
                no_bundle: true,
                ..Opts::default()
            },
            "The image model is not on this PC yet. Get it from the model list first.",
        ),
        (
            Opts {
                cuda_missing: Some("cudart".into()),
                ..Opts::default()
            },
            "Images needs NVIDIA's CUDA libraries (cudart missing). Download them once in Setup.",
        ),
    ];
    for (opts, text) in cases {
        let rig = rig(opts);
        let error = rig.handle.send(send("a cat")).await.unwrap_err();
        assert_eq!(error.to_string(), text);
        assert!(lease::read_lease(&rig.paths).is_none());
        assert!(rig.host.lock().unwrap().is_empty());
        let last = rig.handle.status.borrow().last.clone().unwrap();
        assert_eq!(last.1, TurnStatus::Failed);
        let turn = turn_of(&rig, &last.0);
        assert_eq!(turn.error.as_deref(), Some(text));
        assert_eq!(turn.prompt, "a cat");
    }
}

#[tokio::test]
async fn worker_progress_never_goes_down() {
    // The retry after running out of memory starts the engine's own count again.
    let engine = FakeEngine::new()
        .step_delay(Duration::from_millis(10))
        .fail_memory_once();
    let rig = rig(Opts {
        engine: Some(engine),
        ..Opts::default()
    });
    let mut rx = rig.handle.status.clone();
    let seen = Arc::new(Mutex::new(Vec::<u8>::new()));
    let watcher = {
        let seen = Arc::clone(&seen);
        tokio::spawn(async move {
            while rx.changed().await.is_ok() {
                let state = rx.borrow_and_update().clone();
                if let Some(Progress { percent, .. }) = state.progress {
                    seen.lock().unwrap().push(percent);
                }
                if state.state == State::Idle && state.last.is_some() {
                    break;
                }
            }
        })
    };
    rig.handle.send(send("steady")).await.unwrap();
    tokio::time::timeout(Duration::from_secs(20), watcher)
        .await
        .unwrap()
        .unwrap();
    let seen = seen.lock().unwrap().clone();
    assert!(!seen.is_empty());
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    let _ = Cancel::new();
}

#[tokio::test]
async fn worker_release_gives_the_gpu_back() {
    let rig = rig(Opts::default());
    rig.handle.send(send("x")).await.unwrap();
    finished(&rig).await;
    rig.handle.release().await.unwrap();
    assert!(lease::read_lease(&rig.paths).is_none());
    assert!(!rig.handle.status.borrow().holds_gpu);
    assert_eq!(rig.host.lock().unwrap().last().unwrap(), "start_engine");
    assert!(rig.calls.lock().unwrap().contains(&Call::Stop));
}

#[tokio::test]
async fn worker_second_job_keeps_the_lease_and_engine() {
    let rig = rig(Opts::default());
    let first = rig.handle.send(send("one")).await.unwrap();
    finished(&rig).await;
    let again = SendRequest {
        conversation: Some(first.conversation.clone()),
        ..send("two")
    };
    rig.handle.send(again).await.unwrap();
    let mut rx = rig.handle.status.clone();
    tokio::time::timeout(
        Duration::from_secs(20),
        rx.wait_for(|s| {
            s.last.as_ref().is_some_and(|l| l.0.turn == "t0002") && s.state == State::Idle
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(rig.host.lock().unwrap().len(), 2);
    let stops = rig
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| **c == Call::Stop)
        .count();
    assert_eq!(stops, 0);
}

fn fake_bundle(dir: &std::path::Path) -> crate::error::Result<ImageBundle> {
    Ok(ImageBundle {
        generation: crate::Catalog::built_in().unwrap().generation,
        id: "fake-bundle".into(),
        dir: dir.to_path_buf(),
        diffusion_model: dir.join("d"),
        vae: dir.join("v"),
        llm: dir.join("l"),
        llm_vision: None,
        lora_dir: dir.to_path_buf(),
        lora_file: String::new(),
    })
}

#[tokio::test]
async fn worker_finds_the_engine_and_model_installed_while_running() {
    use std::sync::atomic::Ordering;
    let rig = rig(Opts {
        no_engine_program: true,
        no_bundle: true,
        ..Opts::default()
    });
    let first = rig.handle.send(send("a cat")).await.unwrap_err();
    assert!(matches!(first, ImageError::NeedsEngine), "{first}");
    rig.engine_there.store(true, Ordering::SeqCst);
    let second = rig.handle.send(send("a cat")).await.unwrap_err();
    assert!(matches!(second, ImageError::NeedsModel), "{second}");
    rig.model_there.store(true, Ordering::SeqCst);
    let started = rig.handle.send(send("a cat")).await.unwrap();
    let mut rx = rig.handle.status.clone();
    tokio::time::timeout(
        Duration::from_secs(20),
        rx.wait_for(|s| {
            s.state == State::Idle
                && s.last
                    .as_ref()
                    .is_some_and(|(done, _)| done.turn == started.turn)
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(turn_of(&rig, &started).status, TurnStatus::Done);
}
