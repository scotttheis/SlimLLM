use std::fs;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use crate::book::{BookSettings, LineStatus};
use crate::fakes::FakeEngine;
use crate::session::Session;
use crate::traits::VoiceRef;
use crate::wavio::read_wav;
use crate::worker::{
    GenState, Job, NarratorSnapshot, StaticNarrators, WorkerCmd, WorkerEvent, WorkerOptions,
    spawn_worker, spawn_worker_with_options,
};

fn session(source: &str) -> Arc<Mutex<Session>> {
    Arc::new(Mutex::new(
        Session::from_text(
            "Worker guard test",
            source,
            BookSettings::default(),
            Some("Reader".into()),
        )
        .unwrap(),
    ))
}

fn narrators() -> Arc<StaticNarrators> {
    Arc::new(StaticNarrators::new(
        [NarratorSnapshot {
            name: "Reader".into(),
            voice: VoiceRef::Preset("alice".into()),
            speed: 1.0,
            pitch_semitones: 0.0,
            style: None,
        }],
        Some("Reader".into()),
    ))
}

fn wait_until_complete(worker: &crate::worker::WorkerHandle) -> Vec<WorkerEvent> {
    let mut events = Vec::new();
    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("worker should complete");
        let complete = matches!(event, WorkerEvent::State(GenState::Complete { .. }));
        events.push(event);
        if complete {
            return events;
        }
    }
}

#[test]
fn regeneration_replaces_a_previous_wav_with_a_complete_file() {
    let session = session("Replacement audio.");
    {
        let mut guard = session.lock().unwrap();
        let path = guard.audio_path("1").unwrap();
        fs::write(&path, b"old wav bytes").unwrap();
        guard
            .record_line_done("1", Some("Reader".into()), "old-engine".into(), 1.0)
            .unwrap();
    }
    let worker = spawn_worker(Box::new(FakeEngine::new()), session.clone(), narrators());
    worker
        .send(WorkerCmd::Start(Job::Regen("1".into())))
        .unwrap();

    let events = wait_until_complete(&worker);
    assert!(events.iter().any(|event| matches!(
        event,
        WorkerEvent::LineDone { id, .. } if id == "1"
    )));
    let guard = session.lock().unwrap();
    let path = guard.audio_path("1").unwrap();
    assert_eq!(guard.book().lines[0].status, LineStatus::Done);
    assert_eq!(read_wav(&path).unwrap().1, 24_000);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    worker.shutdown();
}

#[test]
fn active_jobs_reject_another_start_and_expose_the_busy_guard() {
    let worker = spawn_worker(
        Box::new(FakeEngine::new().with_delay(Duration::from_millis(10))),
        session(&format!("{}. Later.", "S".repeat(90))),
        narrators(),
    );
    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    loop {
        if matches!(
            worker.events().recv_timeout(Duration::from_secs(5)).unwrap(),
            WorkerEvent::LineStarted(ref id) if id == "1"
        ) {
            break;
        }
    }
    assert!(worker.is_busy());
    worker.send(WorkerCmd::Start(Job::RegenerateAll)).unwrap();

    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("active worker should reject another job");
        if event == WorkerEvent::Error("already generating".into()) {
            break;
        }
    }
    worker.send(WorkerCmd::Stop).unwrap();
    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("worker should stop after the active line");
        if matches!(
            event,
            WorkerEvent::State(GenState::Idle | GenState::Complete { .. })
        ) {
            break;
        }
    }
    assert!(!worker.is_busy());
    worker.shutdown();
}

#[test]
fn generate_selected_uses_book_order_and_skips_done_lines() {
    let session = session("One. Two. Three.");
    {
        let mut guard = session.lock().unwrap();
        let path = guard.audio_path("2").unwrap();
        fs::write(path, b"old wav bytes").unwrap();
        guard
            .record_line_done("2", Some("Reader".into()), "old-engine".into(), 1.0)
            .unwrap();
    }
    let worker = spawn_worker(Box::new(FakeEngine::new()), session, narrators());
    worker
        .send(WorkerCmd::Start(Job::GenerateSelected(vec![
            "3".into(),
            "2".into(),
            "1".into(),
        ])))
        .unwrap();

    let events = wait_until_complete(&worker);
    let started: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            WorkerEvent::LineStarted(id) => Some(id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(started, ["1", "3"]);
    worker.shutdown();
}

#[test]
fn a_missing_default_narrator_is_reported_in_plain_words() {
    let session = Arc::new(Mutex::new(
        Session::from_text("No narrator", "A line.", BookSettings::default(), None).unwrap(),
    ));
    let narrators = Arc::new(StaticNarrators::new([], None));
    let worker = spawn_worker(Box::new(FakeEngine::new()), session.clone(), narrators);
    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();

    let events = wait_until_complete(&worker);
    assert!(events.contains(&WorkerEvent::LineFailed {
        id: "1".into(),
        error: "No narrator is set for this line.".into(),
    }));
    assert_eq!(
        session.lock().unwrap().book().lines[0].status,
        LineStatus::Failed
    );
    worker.shutdown();
}

/// Regression (session 66): the worker thread's first "idle" report cleared the busy flag even
/// when a Start had already been sent, so the MCP status watcher took the queued job for a
/// finished one and shut the worker down before it began (seen as `active: false`,
/// `state: "preparing"` under load). The wake hook parks the thread right after that first
/// report, which is when the flag must still say busy. A new thread usually runs only after
/// `spawn` returned and Start was sent, so 50 rounds hit the old ordering almost surely.
#[test]
fn a_start_sent_before_the_worker_thread_runs_keeps_it_busy() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for round in 0..50 {
        let (release, parked) = mpsc::channel::<()>();
        let (reached, first_report) = mpsc::channel::<()>();
        let first = AtomicBool::new(true);
        let options = WorkerOptions::default().with_wake(Box::new(move || {
            if first.swap(false, Ordering::SeqCst) {
                let _ = reached.send(());
                let _ = parked.recv_timeout(Duration::from_secs(5));
            }
        }));
        let worker = spawn_worker_with_options(
            Box::new(FakeEngine::new()),
            session("One."),
            narrators(),
            options,
        );
        worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
        first_report
            .recv_timeout(Duration::from_secs(5))
            .expect("the worker reports once it runs");
        assert!(
            worker.is_busy(),
            "round {round}: a queued Start must keep the worker busy"
        );
        release.send(()).unwrap();
        wait_until_complete(&worker);
        assert!(!worker.is_busy());
        worker.shutdown();
    }
}

#[test]
fn wake_callback_runs_once_for_each_worker_event() {
    let (wake_sender, wake_receiver) = mpsc::channel();
    let options = WorkerOptions::default().with_wake(Box::new(move || {
        let _ = wake_sender.send(());
    }));
    let worker = spawn_worker_with_options(
        Box::new(FakeEngine::new()),
        session("One."),
        narrators(),
        options,
    );
    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    let events = wait_until_complete(&worker);

    for _ in 0..events.len() {
        wake_receiver
            .recv_timeout(Duration::from_secs(1))
            .expect("each event should wake the GUI");
    }
    assert!(wake_receiver.try_recv().is_err());
    worker.shutdown();
}
