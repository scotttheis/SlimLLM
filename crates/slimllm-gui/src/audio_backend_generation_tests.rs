use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use slimllm_audio::lease::{BoxFut, Clock, EngineHost, GpuProbe};
use slimllm_audio::{AudioConfig, fakes::FakeFactory};
use slimllm_core::audio_config::ExportFormat;
use slimllm_core::paths::AppPaths;
use tokio::runtime::Handle;

use super::AudioBackend;
use crate::audio_backend::AudioOptions;
use crate::audio_state::AudioAction;
use crate::state::Action;

struct Host;

impl EngineHost for Host {
    fn loaded_models(&self) -> BoxFut<'_, slimllm_core::Result<Vec<String>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn unload(&self, _model: &str) -> BoxFut<'_, slimllm_core::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn stop_engine(&self) -> BoxFut<'_, slimllm_core::Result<bool>> {
        Box::pin(async { Ok(true) })
    }

    fn start_engine(&self) -> BoxFut<'_, slimllm_core::Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

struct Probe;

impl GpuProbe for Probe {
    fn used_mb(&self) -> Option<u32> {
        None
    }
}

struct ClockFake;

impl Clock for ClockFake {
    fn sleep(&self, _duration: Duration) -> BoxFut<'_, ()> {
        Box::pin(async {})
    }
}

fn options(root: &Path) -> AudioOptions {
    let data = root.join("data");
    std::fs::create_dir_all(&data).expect("data folder");
    let config = AudioConfig {
        ffmpeg: "test-ffmpeg".into(),
        export_format: ExportFormat::M4b,
        ..AudioConfig::default()
    };
    AudioOptions {
        config,
        paths: AppPaths::from_roots(root.join("config"), data, None),
        factory: Arc::new(FakeFactory),
        host: Arc::new(Host),
        probe: Arc::new(Probe),
        clock: Arc::new(ClockFake),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn generation_takes_engine_from_shared_and_busy_release_is_refused() {
    let temp = tempfile::tempdir().expect("temporary directory");
    let (mut state, window_backend, _) = crate::backend::tests::setup(None).await;
    let mut backend = AudioBackend::new(
        Handle::current(),
        window_backend.tx.clone(),
        options(temp.path()),
    );
    backend.initialize(&mut state);
    assert_eq!(state.audio.generation.export_format, ExportFormat::M4b);
    assert_eq!(backend.gen_backend.configured_ffmpeg(), "test-ffmpeg");
    state.audio.loaded_model = Some("fake".into());
    state
        .audio
        .narrators
        .set_engine(Some("fake".into()), vec!["alice".into()]);
    state.audio.book.install_session(
        slimllm_audio::session::Session::from_text(
            "Ownership",
            "One line. Two line.",
            slimllm_audio::book::BookSettings::default(),
            None,
        )
        .expect("session"),
    );
    if let Ok(mut shared) = backend.shared.lock() {
        shared.engine = Some(Box::new(slimllm_audio::fakes::FakeEngine::new()));
    }

    let Some(Action::Audio(AudioAction::Gen(action))) = state.audio.request_generate_all() else {
        panic!("Generate All should be enabled");
    };
    backend.perform(&mut state, AudioAction::Gen(action));
    assert!(backend.shared.lock().expect("shared lock").engine.is_none());
    assert!(backend.gen_backend.has_worker());

    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while (state.audio.generating
        || !state
            .audio
            .book
            .rows
            .iter()
            .all(|row| row.status == slimllm_audio::book::LineStatus::Done))
        && tokio::time::Instant::now() < deadline
    {
        backend.tick_generation(&mut state);
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert!(!state.audio.generating);
    assert!(
        state
            .audio
            .book
            .rows
            .iter()
            .all(|row| { row.status == slimllm_audio::book::LineStatus::Done })
    );

    state.audio.generating = true;
    backend.perform(&mut state, AudioAction::Unload);
    assert_eq!(state.audio.error.as_deref(), Some("Stop generation first"));
    backend.perform(&mut state, AudioAction::Release);
    assert_eq!(state.audio.error.as_deref(), Some("Stop generation first"));

    state.audio.generating = false;
    if let Some(shutdown) = backend.gen_backend.shutdown_for_unload(&Handle::current()) {
        shutdown.await.expect("generation shutdown");
    }
}

/// 15.4: the lease is read every second off the window thread, and the window is woken only
/// when it changed. Polling from the window redrew the idle window about twice a second.
#[tokio::test(flavor = "multi_thread")]
async fn the_lease_watch_wakes_the_window_only_when_the_lease_changes() {
    use std::sync::atomic::Ordering;

    use crate::audio_state::AudioReply;
    use crate::state::Reply;

    let temp = tempfile::tempdir().expect("temp dir");
    let data = temp.path().join("data");
    std::fs::create_dir_all(&data).expect("data folder");
    let paths = AppPaths::from_roots(temp.path().join("config"), data, None);
    let (tx, mut rx, wakes) = crate::backend::tests::reply_channel();
    let watch = tokio::spawn(super::watch_lease(
        paths.clone(),
        tx,
        Duration::from_millis(10),
    ));
    let lease_of = |reply: Option<(u64, Reply)>| match reply {
        Some((_, Reply::Audio(AudioReply::LeaseChecked(lease)))) => lease,
        _ => panic!("expected a lease report"),
    };
    let first = tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .expect("first report");
    assert!(lease_of(first).is_none(), "no lease yet");

    // About 30 more reads of the same (missing) lease: none of them wakes the window.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(rx.try_recv().is_err(), "an unchanged lease was reported");
    assert_eq!(wakes.load(Ordering::SeqCst), 1);

    let lease = slimllm_core::engine::lease::Lease::for_this_process("narrator-model");
    slimllm_core::engine::lease::write_lease(&paths, &lease).expect("write lease");
    let changed = tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .expect("change report");
    assert_eq!(
        lease_of(changed).map(|lease| lease.model),
        Some("narrator-model".to_owned())
    );

    drop(rx);
    tokio::time::timeout(Duration::from_secs(3), watch)
        .await
        .expect("the watch ends once the window is gone")
        .expect("watch task");
}
