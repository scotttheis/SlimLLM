use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slimllm_audio::book::BookSettings;
use slimllm_audio::fakes::FakeEngine;
use slimllm_audio::session::Session;
use slimllm_audio::traits::VoiceRef;
use slimllm_audio::worker::{
    GenState, Job, NarratorSnapshot, StaticNarrators, WorkerCmd, WorkerEvent, spawn_worker,
};
use slimllm_sound::{FakeOut, LivePlayer, PlayEvent};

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

#[test]
fn live_worker_clips_play_in_order_with_one_line_queued_and_nothing_saved() {
    let session = Arc::new(Mutex::new(
        Session::from_text(
            "Live playback integration",
            "One. Two. Three. Four.",
            BookSettings::default(),
            Some("Reader".into()),
        )
        .expect("test session should be created"),
    ));
    let mut worker = spawn_worker(Box::new(FakeEngine::new()), session.clone(), narrators());
    worker
        .send(WorkerCmd::Start(Job::LiveStream { from: "1".into() }))
        .expect("live job should start");
    let live_receiver = worker.take_live_audio();
    let output = Arc::new(FakeOut::new());
    let player = LivePlayer::spawn(output.clone(), live_receiver, 0);

    let generation_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(player.queued_ahead() <= 1);
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(2))
            .expect("worker should synthesize the first three lines");
        if event == WorkerEvent::LineStarted("3".into()) {
            break;
        }
        assert!(Instant::now() < generation_deadline);
    }

    let blocked_until = Instant::now() + Duration::from_millis(100);
    while Instant::now() < blocked_until {
        assert!(player.queued_ahead() <= 1);
        match worker.events().recv_timeout(Duration::from_millis(10)) {
            Ok(WorkerEvent::LineStarted(id)) => assert_ne!(id, "4"),
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(error) => panic!("worker event channel closed unexpectedly: {error}"),
        }
    }

    let mut playback_events = Vec::new();
    let mut worker_complete = false;
    let mut finished_lines = Vec::new();
    let playback_deadline = Instant::now() + Duration::from_secs(5);
    while finished_lines.len() < 4 || !worker_complete {
        assert!(
            Instant::now() < playback_deadline,
            "live output did not complete"
        );
        assert!(player.queued_ahead() <= 1);
        output.finish_all();
        while let Ok(event) = worker.events().try_recv() {
            if matches!(event, WorkerEvent::State(GenState::Complete { .. })) {
                worker_complete = true;
            }
        }
        match player.events().recv_timeout(Duration::from_millis(10)) {
            Ok(PlayEvent::LineFinished(id)) => finished_lines.push(id),
            Ok(event) => playback_events.push(event),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(error) => panic!("live player event channel closed unexpectedly: {error}"),
        }
    }

    worker.shutdown();
    loop {
        let event = player
            .events()
            .recv_timeout(Duration::from_secs(2))
            .expect("sender shutdown should end the live stream");
        playback_events.push(event.clone());
        if event == PlayEvent::Finished {
            break;
        }
    }
    player.shutdown();

    let started: Vec<_> = playback_events
        .iter()
        .filter_map(|event| match event {
            PlayEvent::LineStarted(id) => Some(id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(started, ["1", "2", "3", "4"]);
    assert_eq!(finished_lines, ["1", "2", "3", "4"]);
    assert!(
        output
            .played_chunks()
            .iter()
            .any(|chunk| !chunk.samples.is_empty())
    );

    let guard = session
        .lock()
        .expect("session lock should remain available");
    for line in &guard.book().lines {
        assert!(line.audio.is_none());
        assert!(
            fs::metadata(guard.audio_path(&line.id).expect("audio path should exist")).is_err()
        );
    }
}
