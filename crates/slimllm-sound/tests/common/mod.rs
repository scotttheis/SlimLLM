use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use slimllm_sound::{FakeOut, PlayEvent, PlayItem, Player, wav::read_wav, wav::write_wav};

pub fn write_item(directory: &Path, id: &str, samples: &[f32], rate: u32) -> PlayItem {
    let path = directory.join(format!("{id}.wav"));
    write_wav(&path, rate, samples).expect("test WAV should be written");
    PlayItem {
        id: id.to_owned(),
        path,
    }
}

pub fn read_item(item: &PlayItem) -> Vec<f32> {
    read_wav(&item.path).expect("test WAV should be readable").0
}

pub fn wait_for_end(events: &Receiver<PlayEvent>) -> Vec<PlayEvent> {
    let mut result = Vec::new();
    loop {
        let event = events
            .recv_timeout(Duration::from_secs(3))
            .expect("player should emit an end event");
        let ended = matches!(event, PlayEvent::Finished | PlayEvent::Stopped);
        result.push(event);
        if ended {
            return result;
        }
    }
}

pub fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while !condition() {
        assert!(Instant::now() < deadline, "condition did not become true");
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn flatten(output: &FakeOut) -> Vec<f32> {
    output
        .played_chunks()
        .into_iter()
        .flat_map(|chunk| chunk.samples)
        .collect()
}

pub fn started_ids(events: &[PlayEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            PlayEvent::LineStarted(id) => Some(id.clone()),
            _ => None,
        })
        .collect()
}

pub fn new_player(output: &std::sync::Arc<FakeOut>) -> Player {
    Player::new(output.clone()).expect("player thread should start")
}
