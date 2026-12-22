use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::book::BookSettings;
use crate::fakes::FakeEngine;
use crate::session::Session;
use crate::traits::VoiceRef;
use crate::worker::{
    GenState, Job, LiveLine, NarratorSnapshot, StaticNarrators, WorkerCmd, WorkerEvent,
    spawn_worker,
};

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

fn next_live_line(receiver: &std::sync::mpsc::Receiver<LiveLine>) -> LiveLine {
    receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("live line should be queued")
}

#[test]
fn live_stream_queues_at_most_one_line_and_saves_nothing() {
    let session = Arc::new(Mutex::new(
        Session::from_text(
            "Live stream test",
            "One. Two. Three.",
            BookSettings::default(),
            Some("Reader".into()),
        )
        .unwrap(),
    ));
    let worker = spawn_worker(Box::new(FakeEngine::new()), session.clone(), narrators());
    worker
        .send(WorkerCmd::Start(Job::LiveStream { from: "1".into() }))
        .unwrap();

    let mut events = Vec::new();
    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("live stream should start its first two lines");
        let second_started = matches!(&event, WorkerEvent::LineStarted(id) if id == "2");
        events.push(event);
        if second_started {
            break;
        }
    }
    loop {
        match worker.events().recv_timeout(Duration::from_millis(100)) {
            Ok(event) => {
                assert!(!matches!(&event, WorkerEvent::LineStarted(id) if id == "3"));
                events.push(event);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
            Err(error) => panic!("event channel closed before backpressure check: {error}"),
        }
    }

    let first = next_live_line(worker.live_audio());
    assert_eq!(first.id, "1");
    let second = next_live_line(worker.live_audio());
    assert_eq!(second.id, "2");
    let third = next_live_line(worker.live_audio());
    assert_eq!(third.id, "3");
    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("live stream should complete");
        let complete = matches!(event, WorkerEvent::State(GenState::Complete { .. }));
        events.push(event);
        if complete {
            break;
        }
    }

    let guard = session.lock().unwrap();
    for line in &guard.book().lines {
        assert!(line.audio.is_none());
        assert!(fs::metadata(guard.audio_path(&line.id).unwrap()).is_err());
    }
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, WorkerEvent::LineDone { .. }))
    );
    worker.shutdown();
}
