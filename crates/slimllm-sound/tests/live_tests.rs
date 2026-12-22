use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use slimllm_sound::{AudioOut, FakeOut, LiveClip, LivePlayer, PlayEvent};

fn clip(index: usize, samples: usize) -> LiveClip {
    LiveClip {
        id: format!("line-{index}"),
        sample_rate: 1_000,
        samples: vec![index as f32 / 10.0; samples],
    }
}

#[test]
fn producer_can_send_five_clips_through_one_slot_and_playback_stays_ordered() {
    let clips: Vec<_> = (1..=5).map(|index| clip(index, 200)).collect();
    let expected: Vec<_> = clips
        .iter()
        .flat_map(|line| line.samples.iter().copied())
        .collect();
    let (sender, receiver) = mpsc::sync_channel(1);
    let producer = thread::spawn(move || {
        for line in clips {
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_millis(1)));
    let player = LivePlayer::spawn(output.clone(), receiver, 0);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut starts = Vec::new();
    loop {
        assert!(player.queued_ahead() <= 1);
        let event = player
            .events()
            .recv_timeout(Duration::from_millis(100))
            .expect("live player should keep making progress");
        if let PlayEvent::LineStarted(id) = &event {
            starts.push(id.clone());
        }
        if event == PlayEvent::Finished {
            break;
        }
        assert!(Instant::now() < deadline, "live stream did not finish");
    }
    producer
        .join()
        .expect("producer should finish after sending all clips");

    assert_eq!(
        starts,
        (1..=5)
            .map(|index| format!("line-{index}"))
            .collect::<Vec<_>>()
    );
    let played: Vec<_> = output
        .played_chunks()
        .into_iter()
        .flat_map(|chunk| chunk.samples)
        .collect();
    assert_eq!(played, expected);
    assert!(player.queued_ahead() <= 1);
    player.shutdown();
}

#[test]
fn stop_during_a_live_clip_clears_output_and_drains_a_blocked_producer() {
    let (sender, receiver) = mpsc::sync_channel(1);
    let output = Arc::new(FakeOut::new());
    let player = LivePlayer::spawn(output.clone(), receiver, 0);
    let producer = thread::spawn(move || {
        for index in 1..=20 {
            if sender.send(clip(index, 48_000)).is_err() {
                return;
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while !output.is_playing() {
        assert!(Instant::now() < deadline, "live audio was not queued");
        thread::sleep(Duration::from_millis(2));
    }

    let started = Instant::now();
    player.stop();

    assert!(started.elapsed() < Duration::from_millis(50));
    assert!(!output.is_playing());
    assert_eq!(output.pending_chunks(), 0);
    producer.join().expect("stop should unblock the producer");
    player.shutdown();
}

#[test]
fn live_pause_stops_feeding_until_resume() {
    let (sender, receiver) = mpsc::channel();
    sender
        .send(clip(1, 2_000))
        .expect("first line should be sent");
    drop(sender);
    let output = Arc::new(FakeOut::new());
    let player = LivePlayer::spawn(output.clone(), receiver, 0);
    let deadline = Instant::now() + Duration::from_secs(2);
    while output.played_chunks().is_empty() {
        assert!(
            Instant::now() < deadline,
            "live player should start the clip"
        );
        thread::sleep(Duration::from_millis(2));
    }

    player.pause();
    output.finish_all();
    loop {
        let event = player
            .events()
            .recv_timeout(Duration::from_secs(2))
            .expect("live player should acknowledge pause");
        if event == PlayEvent::Paused {
            break;
        }
    }
    let paused_chunks = output.played_chunks().len();
    thread::sleep(Duration::from_millis(30));
    assert_eq!(output.played_chunks().len(), paused_chunks);

    player.resume();
    loop {
        let event = player
            .events()
            .recv_timeout(Duration::from_secs(2))
            .expect("live player should resume");
        if event == PlayEvent::Resumed {
            break;
        }
    }
    while player.queued_ahead() > 1 {
        thread::yield_now();
    }
    player.stop();
    player.shutdown();
}
