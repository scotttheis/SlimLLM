use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slimllm_core::client::ClientSettings;
use slimllm_core::engine::lease::{self, Lease};
use slimllm_core::paths::AppPaths;
use tokio::runtime::Handle;

use super::{Keeper, RETRY_GAP, manages};
use crate::backend::Backend;
use crate::backend::tests::memory_store;
use crate::state::{Action, GuiState};

/// An engine whose `/health` answers 200 only while `up` is true.
fn fake_engine(up: Arc<AtomicBool>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = [0; 2048];
            let _ = stream.read(&mut request);
            let status = if up.load(Ordering::SeqCst) {
                "200 OK"
            } else {
                "503 Service Unavailable"
            };
            let body = r#"{"data":[]}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

struct Fixture {
    state: GuiState,
    backend: Backend,
    up: Arc<AtomicBool>,
    starts: Arc<AtomicUsize>,
    /// What the next starts answer; `None` brings the engine up.
    error: Arc<Mutex<Option<String>>>,
}

impl Fixture {
    fn new() -> Self {
        let up = Arc::new(AtomicBool::new(false));
        let starts = Arc::new(AtomicUsize::new(0));
        let error = Arc::new(Mutex::new(None::<String>));
        let settings = ClientSettings {
            base_url: fake_engine(up.clone()),
            api_key: None,
            model: None,
        };
        let mut backend = Backend::new(
            Handle::current(),
            &settings,
            Arc::new(|| {}),
            memory_store(),
        )
        .unwrap();
        let (hook_up, hook_starts, hook_error) = (up.clone(), starts.clone(), error.clone());
        backend.engine.hook = Some(Arc::new(move || {
            hook_starts.fetch_add(1, Ordering::SeqCst);
            match hook_error.lock().unwrap().clone() {
                Some(error) => Err(error),
                None => {
                    hook_up.store(true, Ordering::SeqCst);
                    Ok(())
                }
            }
        }));
        backend.engine.engine_log = "logs/llama-server.log".into();
        backend.engine.check_every = Duration::ZERO;
        let mut state = GuiState::new(settings);
        state.engine.managed = true;
        Self {
            state,
            backend,
            up,
            starts,
            error,
        }
    }

    /// One look at the engine, waited for and applied.
    async fn look(&mut self) {
        self.backend.engine_tick(&mut self.state);
        self.finish().await;
    }

    async fn finish(&mut self) {
        if let Some(task) = self.backend.engine.task.take() {
            tokio::time::timeout(Duration::from_secs(30), task)
                .await
                .expect("the engine check hung")
                .unwrap();
        }
        self.backend.poll(&mut self.state);
    }

    fn starts(&self) -> usize {
        self.starts.load(Ordering::SeqCst)
    }

    fn stop_engine(&self) {
        self.up.store(false, Ordering::SeqCst);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_the_engine_once_on_open() {
    let mut f = Fixture::new();
    f.state.model_list.error = Some("cannot reach the engine: refused".into());
    for _ in 0..3 {
        f.look().await;
    }
    assert_eq!(f.starts(), 1);
    assert!(!f.state.engine.starting);
    assert_eq!(f.state.engine.failure, None);
    assert_eq!(f.state.model_list.error, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_a_running_engine_alone() {
    let mut f = Fixture::new();
    f.up.store(true, Ordering::SeqCst);
    f.look().await;
    assert_eq!(f.starts(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn never_starts_an_engine_on_another_pc() {
    assert!(manages("http://127.0.0.1:8080", true));
    assert!(!manages("http://127.0.0.1:8080", false));
    assert!(!manages("http://192.168.1.5:8080", true));
    let mut f = Fixture::new();
    f.state.engine.managed = manages("http://192.168.1.5:8080", true);
    assert_eq!(f.backend.engine_tick(&mut f.state), None);
    f.finish().await;
    assert_eq!(f.starts(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn waits_for_audio_then_starts_even_without_a_restart_note() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_roots(dir.path().join("c"), dir.path().into(), None);
    let held = Lease::for_this_process("kokoro");
    assert!(!held.restart_engine);
    lease::write_lease(&paths, &held).unwrap();
    let mut f = Fixture::new();
    let lease_paths = paths.clone();
    f.backend.engine.lease_held =
        Arc::new(move || crate::audio_lease::read(&lease_paths).is_some());
    f.look().await;
    f.look().await;
    assert_eq!(f.starts(), 0);
    assert_eq!(f.state.engine.failure, None);

    lease::remove_lease(&paths);
    f.look().await;
    assert_eq!(f.starts(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn first_run_does_not_start_a_missing_engine() {
    let mut f = Fixture::new();
    f.state.setup.available = true;
    f.look().await;
    assert_eq!(f.starts(), 0, "setup check is still pending");

    let temp = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_roots(temp.path().join("config"), temp.path().join("data"), None);
    let mut config = slimllm_core::config::Config::default();
    config.engine.command = temp.path().join("missing-llama-server");
    let missing = slimllm_core::setup::status(&config, &paths);
    f.state.setup.status = Some(missing);
    f.state.setup.hidden = true;
    f.look().await;
    assert_eq!(f.starts(), 0);
    assert_eq!(f.state.engine.failure, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_again_after_the_engine_stops() {
    let mut f = Fixture::new();
    f.backend.engine.retry_gap = Duration::ZERO;
    f.look().await;
    f.state.model_status = Some("loaded".into());
    f.stop_engine();
    f.look().await;
    assert_eq!(f.starts(), 2);
    assert_eq!(f.state.model_status.as_deref(), Some("unloaded"));
}

#[tokio::test(flavor = "multi_thread")]
async fn tries_at_most_once_a_minute() {
    assert_eq!(RETRY_GAP, Duration::from_secs(60));
    let mut f = Fixture::new();
    f.look().await;
    f.stop_engine();
    f.look().await;
    f.look().await;
    assert_eq!(f.starts(), 1, "the second start has to wait");

    let keeper = Keeper {
        tried_at: Some(Instant::now()),
        ..Keeper::default()
    };
    let tried = keeper.tried_at.unwrap();
    assert!(!keeper.may_try(tried + Duration::from_secs(59)));
    assert!(keeper.may_try(tried + Duration::from_secs(60)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_start_says_why_and_waits_for_retry() {
    let mut f = Fixture::new();
    f.backend.engine.retry_gap = Duration::ZERO;
    *f.error.lock().unwrap() = Some("no such program".into());
    for _ in 0..3 {
        f.look().await;
    }
    assert_eq!(f.starts(), 1, "no loop");
    let failure = f.state.engine.failure.clone().unwrap();
    assert!(failure.contains("no such program"), "{failure}");
    assert!(failure.contains("llama-server.log"), "{failure}");

    *f.error.lock().unwrap() = None;
    f.backend.perform(&mut f.state, Action::RetryEngine);
    f.finish().await;
    assert_eq!(f.starts(), 2);
    assert_eq!(f.state.engine.failure, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_comes_up_elsewhere_clears_the_failure() {
    let mut f = Fixture::new();
    *f.error.lock().unwrap() = Some("boom".into());
    f.look().await;
    assert!(f.state.engine.failure.is_some());
    f.up.store(true, Ordering::SeqCst);
    f.look().await;
    assert_eq!(f.state.engine.failure, None);
    assert_eq!(f.starts(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_leaves_nothing_answering_is_a_failure() {
    let mut f = Fixture::new();
    f.backend.engine.hook = Some(Arc::new(|| Ok(())));
    f.look().await;
    let failure = f.state.engine.failure.clone().unwrap();
    assert!(failure.contains("nothing answers"), "{failure}");
}

#[tokio::test(flavor = "multi_thread")]
async fn audio_taking_the_gpu_during_a_start_is_not_a_failure() {
    let mut f = Fixture::new();
    let taken = Arc::new(AtomicBool::new(false));
    let (set, read) = (taken.clone(), taken);
    f.backend.engine.lease_held = Arc::new(move || read.load(Ordering::SeqCst));
    f.backend.engine.hook = Some(Arc::new(move || {
        set.store(true, Ordering::SeqCst);
        Err("GPU held by Audio".into())
    }));
    f.look().await;
    assert_eq!(f.state.engine.failure, None);
    assert!(!f.state.engine.starting);
}

#[tokio::test(flavor = "multi_thread")]
async fn does_not_start_while_the_app_restarts_the_engine_itself() {
    let mut f = Fixture::new();
    f.state.model_list.folder_busy = true;
    f.look().await;
    assert_eq!(f.starts(), 0);
    f.state.model_list.folder_busy = false;
    f.look().await;
    assert_eq!(f.starts(), 1);
}

/// First-run setup (task 18.1): when its download finishes, the app reads the setup status
/// again and starts the engine at once instead of waiting for the next minute's try.
#[tokio::test(flavor = "multi_thread")]
async fn a_finished_setup_starts_the_engine_and_checks_again() {
    let mut f = Fixture::new();
    let temp = tempfile::tempdir().unwrap();
    let models = temp.path().join("models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("tiny.gguf"), "GGUF").unwrap();
    let program = temp.path().join("llama-server.exe");
    std::fs::write(&program, "x").unwrap();
    let root = temp.path().to_path_buf();
    f.backend.setup.loader = Some(Arc::new(move || {
        let mut config = slimllm_core::config::Config::default();
        config.engine.command.clone_from(&program);
        let paths =
            AppPaths::from_roots(root.join("config"), root.join("data"), Some(models.clone()));
        Ok((config, paths))
    }));
    f.state.setup.available = true;
    // Engine there and a model there: the job has nothing to fetch and finishes at once.
    // The panel marks the download started before the action arrives (view_setup.rs); the
    // backend once took that for a running job and never started it (found in 18.5).
    for _ in 0..2 {
        f.state.setup.status = None;
        f.state.setup.started();
        let start = crate::setup_ui::SetupAction::Start;
        f.backend.perform(&mut f.state, Action::Setup(start));
        assert!(f.state.setup.running);
        let deadline = Instant::now() + Duration::from_secs(30);
        while f.state.setup.running || f.state.setup.status.is_none() {
            assert!(Instant::now() < deadline, "setup never reported back");
            assert!(f.backend.next(&mut f.state).await);
        }
        assert_eq!(f.state.setup.error, None);
        assert!(!f.state.setup.status.as_ref().unwrap().needs_setup);
    }
    f.finish().await;
    assert!(f.starts() >= 1, "the engine was started right away");
}

/// Audio's graphics card libraries (task 18.5): the download runs as a setup job whose
/// progress belongs to the Audio card; finishing it does not start the chat engine.
#[tokio::test(flavor = "multi_thread")]
async fn a_finished_audio_gpu_download_checks_again_without_starting_the_engine() {
    let mut f = Fixture::new();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_path_buf();
    // Already installed, so the job has nothing to fetch.
    let parts = slimllm_core::setup::parts();
    let dir = slimllm_core::setup::cuda_dir(&root.join("data"), parts);
    std::fs::create_dir_all(&dir).unwrap();
    for file in parts
        .cuda
        .files
        .iter()
        .map(String::as_str)
        .chain(["slimllm-engine.json"])
    {
        std::fs::write(dir.join(file), "x").unwrap();
    }
    f.backend.setup.loader = Some(Arc::new(move || {
        let paths = AppPaths::from_roots(root.join("config"), root.join("data"), None);
        Ok((slimllm_core::config::Config::default(), paths))
    }));
    f.state.setup.available = true;
    f.state.setup.started_audio_gpu();
    let action = crate::setup_ui::SetupAction::AudioGpu;
    f.backend.perform(&mut f.state, Action::Setup(action));
    assert!(f.state.setup.running && f.state.setup.audio_gpu_job);
    let deadline = Instant::now() + Duration::from_secs(30);
    while f.state.setup.running || f.state.setup.status.is_none() {
        assert!(Instant::now() < deadline, "setup never reported back");
        assert!(f.backend.next(&mut f.state).await);
    }
    assert_eq!(f.state.setup.error, None);
    let status = f.state.setup.status.as_ref().unwrap();
    #[cfg(target_os = "macos")]
    assert_eq!(
        status.audio_gpu.source,
        slimllm_core::setup::CudaSource::Found
    );
    #[cfg(not(target_os = "macos"))]
    assert_eq!(
        status.audio_gpu.source,
        slimllm_core::setup::CudaSource::Installed
    );
    assert_eq!(f.state.setup.audio_gpu_offer(), None);
    f.finish().await;
    assert_eq!(
        f.starts(),
        0,
        "an Audio download does not start the chat engine"
    );
}
