use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::book::{BookSettings, LineStatus};
use crate::fakes::FakeEngine;
use crate::session::Session;
use crate::traits::VoiceRef;
use crate::wavio::read_wav;
use crate::worker::{
    GenState, Job, NarratorSnapshot, StaticNarrators, WorkerCmd, WorkerEvent, WorkerOptions,
    complete_message, spawn_worker, spawn_worker_with_options,
};

fn session(source: &str) -> Arc<Mutex<Session>> {
    Arc::new(Mutex::new(
        Session::from_text(
            "Worker test",
            source,
            BookSettings::default(),
            Some("Reader".into()),
        )
        .unwrap(),
    ))
}

fn narrator(speed: f32) -> NarratorSnapshot {
    NarratorSnapshot {
        name: "Reader".into(),
        voice: VoiceRef::Preset("alice".into()),
        speed,
        pitch_semitones: 0.0,
        style: None,
    }
}

fn narrators(speed: f32) -> Arc<StaticNarrators> {
    Arc::new(StaticNarrators::new(
        [narrator(speed)],
        Some("Reader".into()),
    ))
}

fn collect_until_complete(worker: &crate::worker::WorkerHandle) -> Vec<WorkerEvent> {
    let mut events = Vec::new();
    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("worker should emit a completion event");
        let complete = matches!(event, WorkerEvent::State(GenState::Complete { .. }));
        events.push(event);
        if complete {
            return events;
        }
    }
}

fn set_old_audio(session: &Arc<Mutex<Session>>, bytes: &[u8]) {
    let mut guard = session.lock().unwrap();
    let path = guard.audio_path("1").unwrap();
    fs::write(path, bytes).unwrap();
    guard
        .record_line_done("1", Some("Reader".into()), "old-engine".into(), 1.0)
        .unwrap();
}

#[test]
fn generate_all_starts_lines_in_book_order() {
    let session = session("One. Two. Three.");
    let worker = spawn_worker(Box::new(FakeEngine::new()), session, narrators(1.0));

    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    let events = collect_until_complete(&worker);
    let started: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            WorkerEvent::LineStarted(id) => Some(id.as_str()),
            _ => None,
        })
        .collect();

    assert_eq!(started, ["1", "2", "3"]);
    worker.shutdown();
}

#[test]
fn pause_finishes_the_current_line_and_continue_resumes_at_first_not_done() {
    let source = format!("{}. Second. Third.", "A".repeat(90));
    let session = session(&source);
    let worker = spawn_worker(
        Box::new(FakeEngine::new().with_delay(Duration::from_millis(15))),
        session.clone(),
        narrators(1.0),
    );
    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();

    let mut events = Vec::new();
    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("worker should pause after line one");
        let first_started = matches!(&event, WorkerEvent::LineStarted(id) if id == "1");
        let paused = matches!(event, WorkerEvent::State(GenState::Paused));
        events.push(event);
        if first_started {
            worker.send(WorkerCmd::Pause).unwrap();
        }
        if paused {
            break;
        }
    }

    let started_before_resume: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            WorkerEvent::LineStarted(id) => Some(id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(started_before_resume, ["1"]);
    assert!(worker.is_busy());
    let guard = session.lock().unwrap();
    assert_eq!(guard.book().lines[0].status, LineStatus::Done);
    assert_eq!(guard.book().lines[1].status, LineStatus::None);
    drop(guard);

    worker.send(WorkerCmd::Continue).unwrap();
    events.extend(collect_until_complete(&worker));
    let started: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            WorkerEvent::LineStarted(id) => Some(id.as_str()),
            _ => None,
        })
        .collect();

    assert_eq!(started, ["1", "2", "3"]);
    assert!(!worker.is_busy());
    worker.shutdown();
}

#[test]
fn failures_are_reported_in_book_order_with_the_plain_words_summary() {
    let session = session("Line 1. Line 2. Line 3. Line 4. Line 5. Line 6. Line 7.");
    let engine = FakeEngine::new()
        .failing_on("Line 3.")
        .failing_on("Line 7.");
    let worker = spawn_worker(Box::new(engine), session, narrators(1.0));

    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    let events = collect_until_complete(&worker);
    let failed = events.iter().find_map(|event| match event {
        WorkerEvent::State(GenState::Complete { failed }) => Some(failed.clone()),
        _ => None,
    });

    assert_eq!(failed, Some(vec!["3".into(), "7".into()]));
    assert_eq!(
        complete_message(&["3".into(), "7".into()]),
        "All complete, 2 lines failed: 3, 7"
    );
    assert_eq!(
        complete_message(&["3".into()]),
        "All complete, 1 line failed: 3"
    );
    worker.shutdown();
}

#[test]
fn edit_during_regeneration_keeps_old_audio_and_leaves_line_stale() {
    let session = session("A long original sentence.");
    set_old_audio(&session, b"existing wav bytes");
    let worker = spawn_worker(
        Box::new(FakeEngine::new().with_delay(Duration::from_millis(35))),
        session.clone(),
        narrators(1.0),
    );
    worker
        .send(WorkerCmd::Start(Job::Regen("1".into())))
        .unwrap();

    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("line should start");
        if matches!(&event, WorkerEvent::LineStarted(id) if id == "1") {
            session
                .lock()
                .unwrap()
                .edit_line_text("1", "The user's new wording.")
                .unwrap();
            break;
        }
    }
    let events = collect_until_complete(&worker);

    assert!(events.contains(&WorkerEvent::LineSkipped("1".into())));
    let guard = session.lock().unwrap();
    assert_eq!(guard.book().lines[0].status, LineStatus::Stale);
    assert_eq!(
        fs::read(guard.audio_path("1").unwrap()).unwrap(),
        b"existing wav bytes"
    );
    assert_eq!(
        fs::read_dir(guard.audio_path("1").unwrap().parent().unwrap())
            .unwrap()
            .count(),
        1
    );
    worker.shutdown();
}

#[test]
fn shutdown_cancels_a_slow_current_line_and_joins_within_two_seconds() {
    let source = format!("{}.", "S".repeat(250));
    let worker = spawn_worker(
        Box::new(FakeEngine::new().with_delay(Duration::from_millis(20))),
        session(&source),
        narrators(1.0),
    );
    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    loop {
        if matches!(
            worker
                .events()
                .recv_timeout(Duration::from_secs(5))
                .unwrap(),
            WorkerEvent::LineStarted(_)
        ) {
            break;
        }
    }

    let started = Instant::now();
    worker.shutdown();
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn stop_mid_line_leaves_status_and_existing_audio_untouched() {
    let session = session(&format!("{}.", "S".repeat(150)));
    set_old_audio(&session, b"existing wav bytes");
    let worker = spawn_worker(
        Box::new(FakeEngine::new().with_delay(Duration::from_millis(40))),
        session.clone(),
        narrators(1.0),
    );
    worker
        .send(WorkerCmd::Start(Job::Regen("1".into())))
        .unwrap();
    loop {
        if matches!(
            worker
                .events()
                .recv_timeout(Duration::from_secs(5))
                .unwrap(),
            WorkerEvent::LineStarted(_)
        ) {
            break;
        }
    }
    worker.send(WorkerCmd::Stop).unwrap();
    let mut events = Vec::new();
    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("worker should stop");
        let idle = matches!(event, WorkerEvent::State(GenState::Idle));
        events.push(event);
        if idle {
            break;
        }
    }

    assert!(!events.iter().any(|event| matches!(
        event,
        WorkerEvent::LineFailed { .. } | WorkerEvent::LineDone { .. }
    )));
    let guard = session.lock().unwrap();
    assert_eq!(guard.book().lines[0].status, LineStatus::Done);
    assert_eq!(
        fs::read(guard.audio_path("1").unwrap()).unwrap(),
        b"existing wav bytes"
    );
    worker.shutdown();
}

#[test]
fn long_line_parts_are_joined_with_the_book_sentence_pause() {
    let settings = BookSettings {
        pause_sentence_ms: 100,
        ..BookSettings::default()
    };
    let session = Arc::new(Mutex::new(
        Session::from_text(
            "Worker test",
            "Placeholder.",
            settings,
            Some("Reader".into()),
        )
        .unwrap(),
    ));
    let text = format!("{}. {}!", "A".repeat(200), "B".repeat(200));
    session.lock().unwrap().edit_line_text("1", &text).unwrap();
    let worker = spawn_worker(Box::new(FakeEngine::new()), session.clone(), narrators(1.0));

    worker
        .send(WorkerCmd::Start(Job::Regen("1".into())))
        .unwrap();
    collect_until_complete(&worker);

    let path = session.lock().unwrap().audio_path("1").unwrap();
    let (samples, rate) = read_wav(&path).unwrap();
    assert_eq!(rate, 24_000);
    assert_eq!(samples.len(), 484_800);
    worker.shutdown();
}

#[test]
fn the_quality_guard_marks_a_fast_line_for_check_but_keeps_it_done() {
    let session = session("Quick line.");
    let options = WorkerOptions::default().with_check_range((0.2, 0.5));
    let worker = spawn_worker_with_options(
        Box::new(FakeEngine::new()),
        session.clone(),
        narrators(1.0),
        options,
    );

    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    let events = collect_until_complete(&worker);

    assert!(events.contains(&WorkerEvent::LineDone {
        id: "1".into(),
        secs: 0.55,
        check: true,
    }));
    assert_eq!(
        session.lock().unwrap().book().lines[0].status,
        LineStatus::Done
    );
    worker.shutdown();
}

#[test]
fn narrator_settings_are_snapshotted_when_the_job_starts() {
    let session = session(&format!("{}. Beta.", "A".repeat(90)));
    let narrators = narrators(1.0);
    let worker = spawn_worker(
        Box::new(FakeEngine::new().with_delay(Duration::from_millis(10))),
        session,
        narrators.clone(),
    );
    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    loop {
        if matches!(
            worker.events().recv_timeout(Duration::from_secs(5)).unwrap(),
            WorkerEvent::LineStarted(ref id) if id == "1"
        ) {
            narrators.insert(narrator(2.0));
            break;
        }
    }
    let events = collect_until_complete(&worker);
    let second_duration = events.iter().find_map(|event| match event {
        WorkerEvent::LineDone { id, secs, .. } if id == "2" => Some(*secs),
        _ => None,
    });

    assert_eq!(second_duration, Some(0.25));
    worker.shutdown();
}

#[test]
fn empty_lines_are_skipped_without_becoming_failures() {
    let session = session("Placeholder.");
    session.lock().unwrap().edit_line_text("1", " \t ").unwrap();
    let worker = spawn_worker(Box::new(FakeEngine::new()), session.clone(), narrators(1.0));

    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    let events = collect_until_complete(&worker);

    assert!(!events.iter().any(|event| matches!(
        event,
        WorkerEvent::LineFailed { .. } | WorkerEvent::LineDone { .. }
    )));
    assert_eq!(
        session.lock().unwrap().book().lines[0].status,
        LineStatus::None
    );
    worker.shutdown();
}
