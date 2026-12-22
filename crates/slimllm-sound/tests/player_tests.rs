mod common;

use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{flatten, new_player, read_item, started_ids, wait_for_end, wait_until, write_item};
use slimllm_sound::{AudioOut, FakeOut, PlayEvent, PlayItem};

fn timed_output() -> Arc<FakeOut> {
    Arc::new(FakeOut::with_chunk_duration(Duration::from_millis(1)))
}

fn ids(items: &[PlayItem]) -> Vec<String> {
    items.iter().map(|item| item.id.clone()).collect()
}

#[test]
fn plays_items_in_given_order_with_the_exact_silence_gap() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let first = write_item(directory.path(), "first", &[0.2; 10], 1_000);
    let second = write_item(directory.path(), "second", &[-0.4; 10], 1_000);
    let output = timed_output();
    let player = new_player(&output);

    player
        .play(vec![second.clone(), first.clone()], 23)
        .expect("play command should be accepted");
    let events = wait_for_end(player.events());

    assert_eq!(started_ids(&events), ["second", "first"]);
    let expected_first = read_item(&second);
    let expected_second = read_item(&first);
    let mut expected = expected_first;
    expected.extend([0.0; 23]);
    expected.extend(expected_second);
    assert_eq!(flatten(&output), expected);
    player.shutdown();
}

#[test]
fn caller_can_play_one_item_a_selection_or_the_whole_list() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let items = [
        write_item(directory.path(), "one", &[0.1; 20], 1_000),
        write_item(directory.path(), "two", &[0.2; 20], 1_000),
        write_item(directory.path(), "three", &[0.3; 20], 1_000),
    ];
    let output = timed_output();
    let player = new_player(&output);

    for selected in [
        vec![items[1].clone()],
        vec![items[2].clone(), items[0].clone()],
        items.to_vec(),
    ] {
        player
            .play(selected.clone(), 0)
            .expect("play command should be accepted");
        let events = wait_for_end(player.events());
        assert_eq!(started_ids(&events), ids(&selected));
    }

    player.shutdown();
}

#[test]
fn a_run_that_is_still_growing_waits_then_plays_later_items_and_ends_when_closed() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let first = write_item(directory.path(), "first", &[0.2; 10], 1_000);
    let second = write_item(directory.path(), "second", &[-0.4; 10], 1_000);
    let output = timed_output();
    let player = new_player(&output);
    let (more, later) = std::sync::mpsc::channel();
    player
        .play_along(vec![first.clone()], later, 7)
        .expect("play command should be accepted");
    let mut events = Vec::new();
    while !events.contains(&PlayEvent::LineFinished("first".into())) {
        let event = player.events().recv_timeout(Duration::from_secs(2));
        events.push(event.expect("the first item should play"));
    }
    std::thread::sleep(Duration::from_millis(40));
    assert!(player.events().try_recv().is_err(), "it waits for more");

    // Pause and resume work while it waits.
    player.pause();
    let event = player.events().recv_timeout(Duration::from_secs(2));
    assert_eq!(event, Ok(PlayEvent::Paused));
    more.send(second.clone()).expect("the run is open");
    std::thread::sleep(Duration::from_millis(40));
    assert!(player.events().try_recv().is_err(), "paused");
    player.resume();
    drop(more);
    let events = wait_for_end(player.events());
    assert_eq!(started_ids(&events), ["second"]);
    assert_eq!(events.last(), Some(&PlayEvent::Finished));
    let mut expected = read_item(&first);
    expected.extend([0.0; 7]);
    expected.extend(read_item(&second));
    assert_eq!(flatten(&output), expected);
    player.shutdown();
}

#[test]
fn pause_stops_feeding_and_resume_continues_without_repeating_samples() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let samples: Vec<f32> = (0..2_000)
        .map(|index| (index % 100) as f32 / 200.0)
        .collect();
    let item = write_item(directory.path(), "long", &samples, 1_000);
    let expected = read_item(&item);
    let output = Arc::new(FakeOut::new());
    let player = new_player(&output);
    player
        .play(vec![item], 0)
        .expect("play command should be accepted");
    wait_until(Duration::from_secs(2), || {
        !output.played_chunks().is_empty()
    });

    player.pause();
    output.finish_all();
    loop {
        let event = player
            .events()
            .recv_timeout(Duration::from_secs(2))
            .expect("player should acknowledge the pause");
        if event == PlayEvent::Paused {
            break;
        }
    }
    let paused_chunk_count = output.played_chunks().len();
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(output.played_chunks().len(), paused_chunk_count);

    player.resume();
    let resume_event = player
        .events()
        .recv_timeout(Duration::from_secs(2))
        .expect("player should acknowledge the resume");
    assert_eq!(resume_event, PlayEvent::Resumed);
    wait_until(Duration::from_secs(2), || {
        output.played_chunks().len() > paused_chunk_count
    });

    loop {
        output.finish_all();
        match player.events().recv_timeout(Duration::from_millis(10)) {
            Ok(PlayEvent::Finished) => break,
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(error) => panic!("player event channel closed unexpectedly: {error}"),
        }
    }
    assert_eq!(flatten(&output), expected);
    player.shutdown();
}

#[test]
fn stop_during_a_long_clip_empties_fake_output_within_fifty_milliseconds() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let item = write_item(directory.path(), "long", &[0.5; 48_000], 48_000);
    let output = Arc::new(FakeOut::new());
    let player = new_player(&output);
    player
        .play(vec![item], 0)
        .expect("play command should be accepted");
    wait_until(Duration::from_secs(2), || output.is_playing());

    let started = Instant::now();
    player.stop();

    assert!(started.elapsed() < Duration::from_millis(50));
    assert!(!output.is_playing());
    assert_eq!(output.pending_chunks(), 0);
    let events = wait_for_end(player.events());
    assert!(events.contains(&PlayEvent::Stopped));
    player.shutdown();
}

#[test]
fn missing_and_corrupt_wavs_fail_and_the_next_valid_line_still_plays() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let missing = PlayItem {
        id: "missing".into(),
        path: directory.path().join("missing.wav"),
    };
    let corrupt_path = directory.path().join("corrupt.wav");
    fs::write(&corrupt_path, b"random corrupt bytes").expect("test data should be written");
    let corrupt = PlayItem {
        id: "corrupt".into(),
        path: corrupt_path,
    };
    let good = write_item(directory.path(), "good", &[0.25; 100], 1_000);
    let output = timed_output();
    let player = new_player(&output);

    player
        .play(vec![missing.clone(), corrupt.clone(), good.clone()], 0)
        .expect("play command should be accepted");
    let events = wait_for_end(player.events());

    let failures: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PlayEvent::LineFailed { id, error } => Some((id.as_str(), error.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(failures.len(), 2);
    assert_eq!(failures[0].0, "missing");
    assert!(failures[0].1.contains(&missing.path.display().to_string()));
    assert_eq!(failures[1].0, "corrupt");
    assert!(failures[1].1.contains(&corrupt.path.display().to_string()));
    assert_eq!(started_ids(&events), ["good"]);
    assert_eq!(flatten(&output), read_item(&good));
    player.shutdown();
}

#[test]
fn an_empty_list_finishes_without_playing_audio() {
    let output = timed_output();
    let player = new_player(&output);

    player
        .play(Vec::new(), 0)
        .expect("empty play should be accepted");
    let events = wait_for_end(player.events());

    assert_eq!(events, [PlayEvent::Finished]);
    assert!(output.played_chunks().is_empty());
    player.shutdown();
}

#[test]
fn shutdown_joins_the_player_thread() {
    let output = Arc::new(FakeOut::new());
    let player = new_player(&output);
    let started = Instant::now();

    player.shutdown();

    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_new_play_command_replaces_the_current_run() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let old = write_item(directory.path(), "old", &[0.1; 48_000], 48_000);
    let replacement = write_item(directory.path(), "replacement", &[0.8; 100], 1_000);
    let output = Arc::new(FakeOut::new());
    let player = new_player(&output);
    player
        .play(vec![old], 0)
        .expect("first play command should be accepted");
    wait_until(Duration::from_secs(2), || {
        !output.played_chunks().is_empty()
    });

    player
        .play(vec![replacement.clone()], 0)
        .expect("replacement play command should be accepted");
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        output.finish_all();
        match player.events().recv_timeout(Duration::from_millis(10)) {
            Ok(event) => {
                let finished = event == PlayEvent::Finished;
                events.push(event);
                if finished {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                assert!(Instant::now() < deadline, "replacement run should finish");
            }
            Err(error) => panic!("player event channel closed unexpectedly: {error}"),
        }
    }

    assert_eq!(started_ids(&events), ["old", "replacement"]);
    assert!(events.contains(&PlayEvent::Stopped));
    assert!(events.contains(&PlayEvent::LineFinished("replacement".into())));
    assert_eq!(
        output
            .played_chunks()
            .last()
            .map(|chunk| chunk.samples.clone()),
        Some(read_item(&replacement))
    );
    player.shutdown();
}
