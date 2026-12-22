//! Players against an output that behaves like a sound card: it pulls a fixed block every
//! 10 ms on its own clock and plays silence when nothing is queued. A gap in the middle of a
//! line is an audible click, so the feeders must top the queue up before it runs dry
//! (15.5: they waited for an empty queue every second, and a busy PC then heard 10-20 ms gaps).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use slimllm_sound::{AudioOut, LiveClip, LivePlayer, PlayEvent, PlayItem, Player, SoundError};

const RATE: u32 = 24_000;
const BLOCK: usize = (RATE / 100) as usize;

#[derive(Default)]
struct Card {
    queue: VecDeque<f32>,
    played: usize,
    starved: usize,
    pushes: usize,
    /// Smallest queue seen when more sound arrived, not counting the line's first push.
    lowest_refill: Option<usize>,
}

/// Pulls `BLOCK` samples every 10 ms; counts silence it had to play after the first sample
/// arrived and before `expected` samples were played.
struct DeviceOut {
    card: Arc<Mutex<Card>>,
    running: Arc<AtomicBool>,
    clock: Option<thread::JoinHandle<()>>,
}

impl DeviceOut {
    fn new(expected: usize) -> Arc<Self> {
        let card = Arc::new(Mutex::new(Card::default()));
        let running = Arc::new(AtomicBool::new(true));
        let clock = {
            let (card, running) = (card.clone(), running.clone());
            thread::spawn(move || {
                let start = Instant::now();
                let mut tick = 0u32;
                while running.load(Ordering::Acquire) {
                    tick += 1;
                    let due = start + Duration::from_millis(10) * tick;
                    if let Some(wait) = due.checked_duration_since(Instant::now()) {
                        thread::sleep(wait);
                    }
                    let mut card = card.lock().expect("card lock");
                    for _ in 0..BLOCK {
                        match card.queue.pop_front() {
                            Some(_) => card.played += 1,
                            None if card.played > 0 && card.played < expected => {
                                card.starved += 1;
                            }
                            None => {}
                        }
                    }
                }
            })
        };
        Arc::new(Self {
            card,
            running,
            clock: Some(clock),
        })
    }

    fn card(&self) -> std::sync::MutexGuard<'_, Card> {
        self.card.lock().expect("card lock")
    }
}

impl Drop for DeviceOut {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(clock) = self.clock.take() {
            let _ = clock.join();
        }
    }
}

impl AudioOut for DeviceOut {
    fn play(&self, chunk: &[f32], sample_rate: u32) -> Result<(), SoundError> {
        assert_eq!(sample_rate, RATE);
        let mut card = self.card();
        if card.pushes > 0 {
            let level = card.queue.len();
            card.lowest_refill = Some(card.lowest_refill.map_or(level, |low| low.min(level)));
        }
        card.pushes += 1;
        card.queue.extend(chunk);
        Ok(())
    }
    fn stop(&self) {
        self.card().queue.clear();
    }
    fn is_playing(&self) -> bool {
        !self.card().queue.is_empty()
    }
    fn queued(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(
            self.card().queue.len() as f64 / f64::from(RATE),
        ))
    }
}

fn tone(seconds: usize) -> Vec<f32> {
    (0..RATE as usize * seconds)
        .map(|i| 0.1 + 0.05 * (i as f32 * 0.03).sin())
        .collect()
}

fn assert_never_ran_dry(device: &DeviceOut) {
    let card = {
        let card = device.card();
        Card {
            queue: VecDeque::new(),
            ..*card
        }
    };
    assert!(
        card.pushes > 20,
        "expected many pushes, got {}",
        card.pushes
    );
    let lowest = card.lowest_refill.unwrap_or(0);
    assert!(
        lowest > 0,
        "the player waited for an empty queue before refilling it"
    );
    assert_eq!(card.starved, 0, "the device played silence mid-line");
}

#[test]
fn file_playback_refills_the_device_before_it_runs_dry() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let samples = tone(4);
    let path = directory.path().join("long.wav");
    slimllm_sound::wav::write_wav(&path, RATE, &samples).expect("test WAV");
    let item = PlayItem {
        id: "long".into(),
        path,
    };
    let device = DeviceOut::new(samples.len());
    let player = Player::new(device.clone()).expect("player");
    player.play(vec![item], 0).expect("play");
    wait_for_finish(player.events());
    player.shutdown();
    assert_never_ran_dry(&device);
}

#[test]
fn live_playback_refills_the_device_before_it_runs_dry() {
    let samples = tone(4);
    let device = DeviceOut::new(samples.len());
    let (clips, receiver) = mpsc::channel::<LiveClip>();
    let player = LivePlayer::spawn(device.clone(), receiver, 0);
    clips
        .send(LiveClip {
            id: "long".into(),
            sample_rate: RATE,
            samples,
        })
        .expect("send clip");
    drop(clips);
    wait_for_finish(player.events());
    player.shutdown();
    assert_never_ran_dry(&device);
}

fn wait_for_finish(events: &mpsc::Receiver<PlayEvent>) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(PlayEvent::Finished) => return,
            Ok(PlayEvent::Stopped) => panic!("playback stopped instead of finishing"),
            Ok(_) => {}
            Err(error) => panic!("playback did not finish: {error}"),
        }
    }
}
