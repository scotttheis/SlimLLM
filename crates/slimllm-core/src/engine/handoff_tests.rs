//! Hand-over steps with a fake host, a fake probe and a fake clock (no GPU, no server).

use std::sync::Mutex;
use std::time::Duration;

use super::*;

#[path = "handoff_owner_tests.rs"]
mod owners;

/// Records every call, in order.
struct FakeHost {
    loaded: Vec<String>,
    running: bool,
    calls: Mutex<Vec<String>>,
    /// When set, `stop` notes whether the lease file already existed, then fails if asked.
    watch: Option<AppPaths>,
    fail_stop: bool,
}

impl FakeHost {
    fn new(loaded: &[&str], running: bool) -> Self {
        Self {
            loaded: loaded.iter().map(ToString::to_string).collect(),
            running,
            calls: Mutex::new(Vec::new()),
            watch: None,
            fail_stop: false,
        }
    }
    fn note(&self, text: String) {
        self.calls.lock().unwrap().push(text);
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl EngineHost for FakeHost {
    fn loaded_models(&self) -> BoxFut<'_, Result<Vec<String>>> {
        Box::pin(async move { Ok(self.loaded.clone()) })
    }
    fn unload(&self, model: &str) -> BoxFut<'_, Result<()>> {
        self.note(format!("unload {model}"));
        Box::pin(async { Ok(()) })
    }
    fn stop_engine(&self) -> BoxFut<'_, Result<bool>> {
        self.note("stop".into());
        if let Some(paths) = &self.watch {
            let leased = lease::lease_file(paths).exists();
            self.note(format!("lease present at stop: {leased}"));
        }
        let running = self.running;
        let fail = self.fail_stop;
        Box::pin(async move {
            if fail {
                Err(Error::Message("stop failed".into()))
            } else {
                Ok(running)
            }
        })
    }
    fn start_engine(&self) -> BoxFut<'_, Result<()>> {
        self.note("start".into());
        Box::pin(async { Ok(()) })
    }
}

/// Plays back a list of readings, then repeats the last one.
struct FakeProbe {
    readings: Mutex<Vec<u32>>,
}

impl FakeProbe {
    fn new(readings: &[u32]) -> Self {
        Self {
            readings: Mutex::new(readings.iter().rev().copied().collect()),
        }
    }
}

impl GpuProbe for FakeProbe {
    fn used_mb(&self) -> Option<u32> {
        let mut readings = self.readings.lock().unwrap();
        if readings.len() > 1 {
            readings.pop()
        } else {
            readings.last().copied()
        }
    }
}

/// Adds up the time it was asked to sleep; never really sleeps.
#[derive(Default)]
struct FakeClock {
    slept: Mutex<Duration>,
}

impl Clock for FakeClock {
    fn sleep(&self, duration: Duration) -> BoxFut<'_, ()> {
        *self.slept.lock().unwrap() += duration;
        Box::pin(async {})
    }
}

fn paths(dir: &std::path::Path) -> AppPaths {
    AppPaths::from_roots(dir.join("config"), dir.to_path_buf(), None)
}

#[tokio::test]
async fn take_unloads_every_model_then_stops_the_engine_then_writes_the_lease() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let host = FakeHost::new(&["big-27b", "small-4b"], true);
    let probe = FakeProbe::new(&[22_000, 1_500]);

    let taken = take_gpu(&host, &probe, &p, Owner::Audio, "kokoro")
        .await
        .unwrap();

    assert_eq!(
        host.calls(),
        ["unload big-27b", "unload small-4b", "stop"],
        "both models are unloaded before the engine is stopped"
    );
    assert_eq!(taken.previous_models, ["big-27b", "small-4b"]);
    assert_eq!(taken.vram_before_mb, Some(22_000));
    assert_eq!(taken.vram_free_mb, Some(1_500));
    let written = lease::read_lease(&p).expect("lease written, owner alive");
    assert_eq!(written.model, "kokoro");
    assert_eq!(written.owner, "audio");
    assert!(written.restart_engine);
}

#[tokio::test]
async fn lease_exists_before_the_engine_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let mut host = FakeHost::new(&["big-27b"], true);
    host.watch = Some(p.clone());
    take_gpu(&host, &FakeProbe::new(&[1_000]), &p, Owner::Audio, "kokoro")
        .await
        .unwrap();
    assert_eq!(
        host.calls(),
        ["unload big-27b", "stop", "lease present at stop: true"]
    );
    assert!(lease::read_lease(&p).unwrap().restart_engine);
}

#[tokio::test]
async fn failed_take_removes_the_lease() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let mut host = FakeHost::new(&["big-27b"], true);
    host.fail_stop = true;
    let error = take_gpu(&host, &FakeProbe::new(&[1_000]), &p, Owner::Audio, "kokoro")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("stop failed"), "{error}");
    assert!(!lease::lease_file(&p).exists(), "no lease left behind");
    assert!(lease::ensure_free(&p).is_ok());
}

#[tokio::test]
async fn start_is_refused_while_the_lease_is_held() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    take_gpu(
        &FakeHost::new(&[], true),
        &FakeProbe::new(&[1_000]),
        &p,
        Owner::Audio,
        "kokoro",
    )
    .await
    .unwrap();
    let message = lease::ensure_free(&p).unwrap_err().to_string();
    assert!(
        message.starts_with(&format!("GPU held by Audio (pid {}", std::process::id())),
        "{message}"
    );
    assert!(message.contains("slimllm audio release"), "{message}");
}

#[tokio::test]
async fn second_take_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let probe = FakeProbe::new(&[1_000]);
    take_gpu(
        &FakeHost::new(&[], true),
        &probe,
        &p,
        Owner::Audio,
        "kokoro",
    )
    .await
    .unwrap();
    let host = FakeHost::new(&["x"], true);
    let error = take_gpu(&host, &probe, &p, Owner::Audio, "other")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("GPU held by Audio"), "{error}");
    assert!(host.calls().is_empty(), "nothing was touched");
}

#[tokio::test]
async fn give_back_waits_for_vram_deletes_the_lease_and_restarts_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let host = FakeHost::new(&["big-27b"], true);
    // free = 1500; the audio engine uses ~6 GB, then it falls in two polls.
    let probe = FakeProbe::new(&[20_000, 1_500, 6_500, 4_000, 1_600]);
    let taken = take_gpu(&host, &probe, &p, Owner::Audio, "kokoro")
        .await
        .unwrap();
    let clock = FakeClock::default();

    let report = give_back(taken, &host, &probe, &clock, &p).await.unwrap();

    assert_eq!(report.vram_after_mb, Some(1_600));
    assert_eq!(*clock.slept.lock().unwrap(), VRAM_POLL * 2);
    assert!(report.engine_restarted);
    assert_eq!(report.previous_models, ["big-27b"]);
    assert!(!lease::lease_file(&p).exists());
    assert_eq!(host.calls().last().map(String::as_str), Some("start"));
    assert!(lease::ensure_free(&p).is_ok());
}

#[tokio::test]
async fn give_back_stops_waiting_after_ten_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let host = FakeHost::new(&[], true);
    let probe = FakeProbe::new(&[1_500, 1_500, 9_000]); // never falls
    let taken = take_gpu(&host, &probe, &p, Owner::Audio, "kokoro")
        .await
        .unwrap();
    let clock = FakeClock::default();

    let report = give_back(taken, &host, &probe, &clock, &p).await.unwrap();

    assert_eq!(report.waited, VRAM_WAIT);
    assert_eq!(*clock.slept.lock().unwrap(), VRAM_WAIT);
    assert!(
        !lease::lease_file(&p).exists(),
        "the lease is deleted anyway"
    );
    assert!(report.engine_restarted);
}

#[tokio::test]
async fn give_back_accepts_the_remaining_cuda_driver_context() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let host = FakeHost::new(&[], true);
    let probe = FakeProbe::new(&[1_000, 1_000, 1_313]);
    let taken = take_gpu(&host, &probe, &p, Owner::Audio, "kokoro")
        .await
        .unwrap();
    let clock = FakeClock::default();
    let report = give_back(taken, &host, &probe, &clock, &p).await.unwrap();
    assert_eq!(report.waited, Duration::ZERO);
    assert!(!lease::lease_file(&p).exists());
    assert!(report.engine_restarted);
}

#[tokio::test]
async fn engine_that_was_not_running_is_not_started_by_give_back() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let host = FakeHost::new(&[], false);
    let probe = FakeProbe::new(&[1_000]);
    let taken = take_gpu(&host, &probe, &p, Owner::Audio, "kokoro")
        .await
        .unwrap();
    assert!(!taken.engine_was_running);
    let report = give_back(taken, &host, &probe, &FakeClock::default(), &p)
        .await
        .unwrap();
    assert!(!report.engine_restarted);
    assert!(!host.calls().contains(&"start".to_string()));
}

#[tokio::test]
async fn unreadable_vram_does_not_block_give_back() {
    struct NoProbe;
    impl GpuProbe for NoProbe {
        fn used_mb(&self) -> Option<u32> {
            None
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let host = FakeHost::new(&[], true);
    let taken = take_gpu(&host, &NoProbe, &p, Owner::Audio, "kokoro")
        .await
        .unwrap();
    let clock = FakeClock::default();
    give_back(taken, &host, &NoProbe, &clock, &p).await.unwrap();
    assert_eq!(*clock.slept.lock().unwrap(), Duration::ZERO);
}

#[tokio::test]
async fn stale_lease_is_cleaned_and_a_new_take_works() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let mut old = lease::Lease::for_this_process("kokoro");
    old.pid = u32::MAX - 1; // no such process
    old.pid_name = None;
    lease::write_lease(&p, &old).unwrap();

    assert!(lease::read_lease(&p).is_none(), "a dead owner means free");
    assert!(!lease::lease_file(&p).exists(), "and the file is removed");
    take_gpu(
        &FakeHost::new(&[], true),
        &FakeProbe::new(&[1]),
        &p,
        Owner::Audio,
        "kokoro",
    )
    .await
    .unwrap();
}

/// A process that lives for a while, standing in for "Audio running in another program".
fn sleeper() -> std::process::Child {
    #[cfg(windows)]
    let mut command = std::process::Command::new("ping");
    #[cfg(windows)]
    command.args(["-n", "30", "127.0.0.1"]);
    #[cfg(unix)]
    let mut command = std::process::Command::new("sleep");
    #[cfg(unix)]
    command.arg("30");
    command.stdout(std::process::Stdio::null()).spawn().unwrap()
}

#[tokio::test]
async fn release_refuses_a_living_foreign_owner_unless_forced() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let mut child = sleeper();
    let mut foreign = lease::Lease::for_this_process("kokoro");
    foreign.pid = child.id();
    foreign.pid_name = process::process_name(child.id());
    foreign.restart_engine = true;
    lease::write_lease(&p, &foreign).unwrap();
    let host = FakeHost::new(&[], false);

    let outcome = release(&host, &p, Owner::Audio, false).await.unwrap();
    assert!(matches!(outcome, ReleaseOutcome::OwnerRunning(ref l) if l.pid == child.id()));
    assert!(lease::lease_file(&p).exists(), "nothing was released");
    assert!(host.calls().is_empty());

    let outcome = release(&host, &p, Owner::Audio, true).await.unwrap();
    assert!(matches!(
        outcome,
        ReleaseOutcome::Released {
            engine_restarted: true,
            ..
        }
    ));
    assert_eq!(host.calls(), ["start"]);
    assert!(!lease::lease_file(&p).exists());
    assert!(matches!(
        release(&host, &p, Owner::Audio, false).await.unwrap(),
        ReleaseOutcome::NotHeld
    ));
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn nvidia_smi_output_is_parsed() {
    assert_eq!(parse_used_mb("1666\n"), Some(1666));
    assert_eq!(parse_used_mb("22000\n1500\n"), Some(22000));
    assert_eq!(parse_used_mb(""), None);
    assert_eq!(parse_used_mb("N/A\n"), None);
}
