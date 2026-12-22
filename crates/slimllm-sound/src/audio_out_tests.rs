//! `CpalOut` with a fake device: the stream closes after silence or a device error and opens
//! again for the next sound (15.5).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

const RATE: u32 = 1_000;
const IDLE: Duration = Duration::from_millis(50);

/// Counts streams dropped; one per test, as an opener is a plain `fn`.
struct Stream(&'static AtomicUsize);

impl Drop for Stream {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn fake(
    closed: &'static AtomicUsize,
    lost_slot: &'static Mutex<Option<Arc<AtomicBool>>>,
    lost: Arc<AtomicBool>,
) -> Result<Opened, SoundError> {
    *lost_slot.lock().expect("lost slot") = Some(lost);
    Ok((
        Box::new(Stream(closed)),
        Arc::new(SampleQueue::new(RATE)?),
        RATE,
    ))
}

fn wait_for(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn drain(output: &CpalOut) {
    let queue = output.shared.state().queue.clone();
    while queue.is_playing() {
        queue.pop();
    }
}

#[test]
fn the_stream_closes_after_silence_and_opens_again_for_the_next_sound() {
    static CLOSED: AtomicUsize = AtomicUsize::new(0);
    static LOST: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
    fn opener(_: &str, lost: Arc<AtomicBool>) -> Result<Opened, SoundError> {
        fake(&CLOSED, &LOST, lost)
    }
    let output = CpalOut::with_opener("", opener, IDLE).expect("fake output");
    assert!(output.is_open());
    output.play(&[0.5; 100], RATE).expect("play");
    assert!(output.is_playing());
    drain(&output);

    wait_for("closed after silence", || !output.is_open());
    assert_eq!(CLOSED.load(Ordering::SeqCst), 1, "the stream was dropped");
    assert!(!output.is_playing());

    output.play(&[0.5; 100], RATE).expect("play after closing");
    assert!(output.is_open() && output.is_playing());
    assert_eq!(output.shared.opened.load(Ordering::SeqCst), 2);
}

#[test]
fn queued_sound_keeps_the_stream_open_past_the_idle_time() {
    static CLOSED: AtomicUsize = AtomicUsize::new(0);
    static LOST: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
    fn opener(_: &str, lost: Arc<AtomicBool>) -> Result<Opened, SoundError> {
        fake(&CLOSED, &LOST, lost)
    }
    let output = CpalOut::with_opener("", opener, IDLE).expect("fake output");
    output.play(&[0.5; 100], RATE).expect("play");
    std::thread::sleep(IDLE * 2 + Duration::from_millis(600));
    assert!(
        output.is_open() && output.is_playing(),
        "closed while sound was queued"
    );
    // Silence counts from when the queue ran empty, so it does not close at once.
    drain(&output);
    std::thread::sleep(Duration::from_millis(10));
    assert!(output.is_open());
    wait_for("closed after silence", || !output.is_open());
    assert_eq!(CLOSED.load(Ordering::SeqCst), 1);
}

#[test]
fn a_device_error_clears_the_queue_and_the_next_sound_opens_it_again() {
    static CLOSED: AtomicUsize = AtomicUsize::new(0);
    static LOST: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
    fn opener(_: &str, lost: Arc<AtomicBool>) -> Result<Opened, SoundError> {
        fake(&CLOSED, &LOST, lost)
    }
    // Long idle time: only the error may close it.
    let output = CpalOut::with_opener("", opener, Duration::from_secs(600)).expect("fake output");
    output.play(&[0.5; 500], RATE).expect("play");
    assert!(output.is_playing());

    // The device goes away: its callback stops taking samples and reports an error.
    let flag = LOST.lock().expect("lost slot").clone().expect("opened");
    flag.store(true, Ordering::SeqCst);
    wait_for("playback ends after the error", || !output.is_playing());
    assert!(!output.is_open());
    assert_eq!(CLOSED.load(Ordering::SeqCst), 1);

    output
        .play(&[0.5; 100], RATE)
        .expect("play on the new device");
    assert!(output.is_playing());
    assert_eq!(output.shared.opened.load(Ordering::SeqCst), 2);
}

#[test]
fn a_device_that_cannot_open_is_reported_by_new() {
    fn opener(_: &str, _: Arc<AtomicBool>) -> Result<Opened, SoundError> {
        Err(SoundError::NoOutputDevice("none here".into()))
    }
    let error = CpalOut::with_opener("", opener, IDLE)
        .err()
        .expect("no device is an error");
    assert!(error.to_string().contains("none here"), "{error}");
}
