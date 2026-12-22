use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use slimllm_audio::lease::{BoxFut, Clock, EngineHost, GpuProbe};
use slimllm_audio::{AudioConfig, Device, fakes::FakeFactory};
use slimllm_core::engine::{ModelEntry as ChatModelEntry, lease};
use slimllm_core::paths::AppPaths;
use tokio::runtime::Handle;

use super::{AudioBackend, AudioOptions};
use crate::audio_state::AudioAction;
use crate::audio_words::WordAction;
use crate::backend::Backend;
use crate::state::{Action, GuiState};

#[derive(Default)]
struct FakeHost {
    loaded: Vec<String>,
    unloaded: Mutex<Vec<String>>,
    stopped: AtomicUsize,
    started: AtomicUsize,
}

impl FakeHost {
    fn with_loaded(loaded: &[&str]) -> Self {
        Self {
            loaded: loaded.iter().map(|id| (*id).into()).collect(),
            ..Self::default()
        }
    }
}

impl EngineHost for FakeHost {
    fn loaded_models(&self) -> BoxFut<'_, slimllm_core::Result<Vec<String>>> {
        Box::pin(async { Ok(self.loaded.clone()) })
    }

    fn unload(&self, model: &str) -> BoxFut<'_, slimllm_core::Result<()>> {
        let model = model.to_owned();
        Box::pin(async move {
            self.unloaded.lock().unwrap().push(model);
            Ok(())
        })
    }

    fn stop_engine(&self) -> BoxFut<'_, slimllm_core::Result<bool>> {
        Box::pin(async {
            self.stopped.fetch_add(1, Ordering::SeqCst);
            Ok(true)
        })
    }

    fn start_engine(&self) -> BoxFut<'_, slimllm_core::Result<()>> {
        Box::pin(async {
            self.started.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

#[derive(Default)]
struct FakeProbe(Mutex<VecDeque<Option<u32>>>);

impl FakeProbe {
    fn with_values(values: &[Option<u32>]) -> Self {
        Self(Mutex::new(values.iter().copied().collect()))
    }
}

impl GpuProbe for FakeProbe {
    fn used_mb(&self) -> Option<u32> {
        self.0.lock().unwrap().pop_front().flatten()
    }
}

struct FakeClock;

impl Clock for FakeClock {
    fn sleep(&self, _duration: Duration) -> BoxFut<'_, ()> {
        Box::pin(async {})
    }
}

fn paths(root: &Path) -> AppPaths {
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    AppPaths::from_roots(root.join("config"), data, None)
}

fn options(paths: AppPaths, host: Arc<FakeHost>, probe: Arc<FakeProbe>) -> AudioOptions {
    AudioOptions {
        config: AudioConfig::default(),
        paths,
        factory: Arc::new(FakeFactory),
        host,
        probe,
        clock: Arc::new(FakeClock),
    }
}

async fn wait_for_audio_reply(backend: &mut Backend, state: &mut GuiState) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while state.audio.busy {
            assert!(backend.next(state).await, "reply channel closed");
        }
    })
    .await
    .expect("Audio backend timed out");
}

fn chat_model(id: &str, status: &str) -> ChatModelEntry {
    ChatModelEntry {
        id: id.into(),
        status: Some(status.into()),
        size_bytes: None,
    }
}

#[test]
fn window_shutdown_outside_tokio_returns_the_gpu_and_restarts_chat() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let paths = paths(temp.path());
    let host = Arc::new(FakeHost::default());
    let probe = Arc::new(FakeProbe::with_values(&[Some(2000), Some(700), Some(700)]));
    let (mut audio, _backend, _server) = runtime.block_on(async {
        let (_, backend, server) = crate::backend::tests::setup(None).await;
        let mut audio = AudioBackend::new(
            Handle::current(),
            backend.tx.clone(),
            options(paths.clone(), Arc::clone(&host), probe),
        );
        let model = audio.factory.installed(&AudioConfig::default()).remove(0);
        audio.load(model, Device::Gpu);
        tokio::time::timeout(Duration::from_secs(3), async {
            while !audio.operation.as_ref().unwrap().is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        (audio, backend, server)
    });
    assert!(lease::lease_file(&paths).exists());
    audio.shutdown();
    assert!(!lease::lease_file(&paths).exists());
    assert_eq!(host.started.load(Ordering::SeqCst), 1);
    assert!(audio.shared.lock().unwrap().engine.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn confirmation_cancel_and_confirm_run_the_gpu_lease_path() {
    let temp = tempfile::tempdir().unwrap();
    let paths = paths(temp.path());
    let host = Arc::new(FakeHost::with_loaded(&["chat-model"]));
    let probe = Arc::new(FakeProbe::with_values(&[Some(2200), Some(600), Some(700)]));
    let (mut state, mut backend, _) = crate::backend::tests::setup(Some("chat-model")).await;
    backend.set_audio_backend(
        AudioBackend::new(
            Handle::current(),
            backend.tx.clone(),
            options(paths.clone(), Arc::clone(&host), Arc::clone(&probe)),
        ),
        &mut state,
    );
    state.model_list.models = vec![chat_model("chat-model", "loaded")];

    assert!(state.audio.request_load(&state.model_list).is_none());
    assert_eq!(
        state
            .audio
            .confirm_modal
            .as_ref()
            .map(|modal| modal.chat_model.as_str()),
        Some("chat-model")
    );
    assert!(!lease::lease_file(&paths).exists());
    state.audio.cancel_confirm();
    assert!(!state.audio.busy);
    assert!(!lease::lease_file(&paths).exists());
    assert_eq!(host.stopped.load(Ordering::SeqCst), 0);

    assert!(state.audio.request_load(&state.model_list).is_none());
    state.audio.confirm_modal.as_mut().unwrap().dont_ask_again = true;
    let action = state.audio.confirm_load().expect("confirmed GPU load");
    assert!(matches!(
        action,
        Action::Audio(AudioAction::Load {
            device: Device::Gpu,
            ..
        })
    ));
    backend.perform(&mut state, action);
    wait_for_audio_reply(&mut backend, &mut state).await;

    assert!(
        lease::lease_file(&paths).exists(),
        "error={:?}, loaded={:?}, lease={:?}, busy={}, host stopped={}, unloaded={:?}",
        state.audio.error,
        state.audio.loaded_model,
        state.audio.lease,
        state.audio.busy,
        host.stopped.load(Ordering::SeqCst),
        host.unloaded.lock().unwrap()
    );
    assert_eq!(state.audio.loaded_model.as_deref(), Some("fake"));
    assert_eq!(state.audio.previous_models, ["chat-model"]);
    assert!(!state.audio.confirm_unload);
    assert_eq!(state.audio.vram_before_mb, Some(2200));
    assert_eq!(state.audio.vram_free_mb, Some(600));
    assert_eq!(host.unloaded.lock().unwrap().as_slice(), ["chat-model"]);

    let unload = state.audio.request_unload().expect("unload model");
    backend.perform(&mut state, unload);
    wait_for_audio_reply(&mut backend, &mut state).await;
    assert!(!lease::lease_file(&paths).exists());
    assert_eq!(host.started.load(Ordering::SeqCst), 1);

    let next_load = state.audio.request_load(&state.model_list);
    assert!(matches!(
        next_load,
        Some(Action::Audio(AudioAction::Load { .. }))
    ));
    assert!(state.audio.confirm_modal.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn cpu_load_never_takes_or_writes_a_gpu_lease() {
    let temp = tempfile::tempdir().unwrap();
    let paths = paths(temp.path());
    let host = Arc::new(FakeHost::with_loaded(&["chat-model"]));
    let probe = Arc::new(FakeProbe::default());
    let (mut state, mut backend, _) = crate::backend::tests::setup(Some("chat-model")).await;
    backend.set_audio_backend(
        AudioBackend::new(
            Handle::current(),
            backend.tx.clone(),
            options(paths.clone(), Arc::clone(&host), Arc::clone(&probe)),
        ),
        &mut state,
    );
    state.model_list.models = vec![chat_model("chat-model", "loaded")];
    state.audio.device = Device::Cpu;

    let action = state
        .audio
        .request_load(&state.model_list)
        .expect("CPU load");
    assert!(matches!(
        action,
        Action::Audio(AudioAction::Load {
            device: Device::Cpu,
            ..
        })
    ));
    backend.perform(&mut state, action);
    wait_for_audio_reply(&mut backend, &mut state).await;

    assert_eq!(state.audio.loaded_model.as_deref(), Some("fake"));
    assert!(!lease::lease_file(&paths).exists());
    assert_eq!(host.stopped.load(Ordering::SeqCst), 0);
    assert!(host.unloaded.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn release_deletes_the_lease_restarts_chat_and_restores_send_and_reload() {
    let temp = tempfile::tempdir().unwrap();
    let paths = paths(temp.path());
    let host = Arc::new(FakeHost::with_loaded(&["chat-model"]));
    let probe = Arc::new(FakeProbe::with_values(&[Some(2000), Some(500), Some(650)]));
    let (mut state, mut backend, _) = crate::backend::tests::setup(Some("chat-model")).await;
    backend.set_audio_backend(
        AudioBackend::new(
            Handle::current(),
            backend.tx.clone(),
            options(paths.clone(), Arc::clone(&host), Arc::clone(&probe)),
        ),
        &mut state,
    );
    state.audio.confirm_unload = false;
    state.model_list.models = vec![chat_model("chat-model", "loaded")];

    let load = state
        .audio
        .request_load(&state.model_list)
        .expect("GPU load");
    backend.perform(&mut state, load);
    wait_for_audio_reply(&mut backend, &mut state).await;
    assert!(
        lease::lease_file(&paths).exists(),
        "error={:?}, loaded={:?}, lease={:?}, busy={}, host stopped={}",
        state.audio.error,
        state.audio.loaded_model,
        state.audio.lease,
        state.audio.busy,
        host.stopped.load(Ordering::SeqCst)
    );
    state.input = "chat after release".into();
    assert!(state.submit().is_none(), "send is blocked while leased");
    assert_eq!(state.input, "chat after release");

    let release = state.audio.request_release().expect("release");
    backend.perform(&mut state, release);
    wait_for_audio_reply(&mut backend, &mut state).await;

    assert!(!lease::lease_file(&paths).exists());
    assert!(state.audio.lease.is_none());
    assert_eq!(host.started.load(Ordering::SeqCst), 1);
    assert_eq!(state.audio.previous_models, ["chat-model"]);
    assert!(matches!(
        state.request_reload_chat_model("chat-model"),
        Some(Action::LoadModel(model)) if model == "chat-model"
    ));
    assert!(matches!(state.submit(), Some(Action::Send(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn word_replacer_action_runs_when_its_dispatch_sets_audio_busy() {
    let temp = tempfile::tempdir().unwrap();
    let paths = paths(temp.path());
    let host = Arc::new(FakeHost::default());
    let probe = Arc::new(FakeProbe::default());
    let (mut state, mut backend, _) = crate::backend::tests::setup(None).await;
    backend.set_audio_backend(
        AudioBackend::new(
            Handle::current(),
            backend.tx.clone(),
            options(paths, host, probe),
        ),
        &mut state,
    );

    let action = state
        .audio
        .request_word_action(WordAction::SaveList {
            name: "House style".into(),
            rules: Vec::new(),
        })
        .expect("the idle Audio state accepts a word list save");
    assert!(state.audio.busy);

    backend.perform(&mut state, action);
    wait_for_audio_reply(&mut backend, &mut state).await;

    assert_eq!(state.audio.words.list_names, ["House style"]);
    assert!(!state.audio.busy);
}

#[tokio::test(flavor = "multi_thread")]
async fn release_against_an_images_lease_shows_the_held_by_other_sentence() {
    let temp = tempfile::tempdir().unwrap();
    let paths = paths(temp.path());
    let host = Arc::new(FakeHost::default());
    let probe = Arc::new(FakeProbe::default());
    let (mut state, mut backend, _) = crate::backend::tests::setup(None).await;
    backend.set_audio_backend(
        AudioBackend::new(
            Handle::current(),
            backend.tx.clone(),
            options(paths.clone(), host, probe),
        ),
        &mut state,
    );
    let held = lease::Lease::new(lease::Owner::Images, "flux");
    std::fs::create_dir_all(paths.data_dir()).unwrap();
    lease::write_lease(&paths, &held).unwrap();
    state.audio.lease = Some(held.clone());

    let release = state.audio.request_release().expect("release");
    backend.perform(&mut state, release);
    wait_for_audio_reply(&mut backend, &mut state).await;

    assert_eq!(
        state.audio.error.as_deref(),
        Some(
            format!(
                "The graphics card is held by Images (pid {}). Release it with `slimllm image release`.",
                held.pid
            )
            .as_str()
        )
    );
    assert!(lease::lease_file(&paths).exists());
}
