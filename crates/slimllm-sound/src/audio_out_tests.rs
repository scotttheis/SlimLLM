//! `CpalOut` with a fake device: the stream closes after silence and opens again for the next
//! sound (15.5), and sound moves to the next device when one goes away.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

const RATE: u32 = 1_000;
const IDLE: Duration = Duration::from_millis(50);
const SHORT: Limits = Limits {
    idle_close: IDLE,
    give_up: Duration::from_millis(500),
};
/// Only a lost device may close the stream.
const LONG: Limits = Limits {
    idle_close: Duration::from_secs(600),
    give_up: Duration::from_millis(500),
};

/// Counts streams dropped; one per test, as an opener is a plain `fn`.
struct Stream(&'static AtomicUsize);

impl Held for Stream {}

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
    let output = CpalOut::with_opener("", opener, SHORT).expect("fake output");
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
    let output = CpalOut::with_opener("", opener, SHORT).expect("fake output");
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

fn lose(slot: &'static Mutex<Option<Arc<AtomicBool>>>) {
    let flag = slot.lock().expect("lost slot").clone().expect("opened");
    flag.store(true, Ordering::SeqCst);
}

#[test]
fn sound_carries_on_where_it_was_when_the_device_changes() {
    static CLOSED: AtomicUsize = AtomicUsize::new(0);
    static OPENS: AtomicUsize = AtomicUsize::new(0);
    static LOST: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
    // The next device cannot be opened at once, and runs at twice the rate.
    fn opener(_: &str, lost: Arc<AtomicBool>) -> Result<Opened, SoundError> {
        match OPENS.fetch_add(1, Ordering::SeqCst) {
            0 => fake(&CLOSED, &LOST, lost),
            1 | 2 => Err(SoundError::NoOutputDevice("changing".into())),
            _ => Ok((
                Box::new(Stream(&CLOSED)),
                Arc::new(SampleQueue::new(RATE * 2)?),
                RATE * 2,
            )),
        }
    }
    for paused in [false, true] {
        OPENS.store(0, Ordering::SeqCst);
        CLOSED.store(0, Ordering::SeqCst);
        let output = CpalOut::with_opener("", opener, LONG).expect("fake output");
        output.set_paused(paused);
        output.play(&[0.5; 5_000], RATE).expect("play");
        lose(&LOST);
        wait_for("the old stream is dropped", || {
            CLOSED.load(Ordering::SeqCst) == 1
        });
        // Meanwhile it still counts as playing, and more sound is welcome.
        assert!(output.is_playing() && output.is_waiting());
        output.play(&[0.5; 1_000], RATE).expect("play in between");
        wait_for("the next device", || {
            output.shared.opened.load(Ordering::SeqCst) == 2
        });
        assert!(!output.is_waiting());
        assert_eq!(output.device_sample_rate(), RATE * 2);
        let left = output.queued().expect("known").as_secs_f64();
        assert!((left - 6.0).abs() < 0.1, "{left} s of 6 left");
        let next = output.shared.state().queue.pop();
        assert_eq!(next == 0.0, paused, "still paused only if it was: {next}");
    }
}

#[test]
fn without_any_device_the_sound_ends_and_the_next_one_reports_it() {
    static CLOSED: AtomicUsize = AtomicUsize::new(0);
    static OPENS: AtomicUsize = AtomicUsize::new(0);
    static LOST: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
    fn opener(_: &str, lost: Arc<AtomicBool>) -> Result<Opened, SoundError> {
        match OPENS.fetch_add(1, Ordering::SeqCst) {
            0 => fake(&CLOSED, &LOST, lost),
            _ => Err(SoundError::NoOutputDevice("none here".into())),
        }
    }
    let output = CpalOut::with_opener("", opener, LONG).expect("fake output");
    output.play(&[0.5; 500], RATE).expect("play");
    lose(&LOST);
    wait_for("it gives up", || !output.is_playing());
    assert!(!output.is_open());
    assert!(output.play(&[0.5; 100], RATE).is_err());
}

#[test]
fn stop_works_while_there_is_no_device() {
    static CLOSED: AtomicUsize = AtomicUsize::new(0);
    static OPENS: AtomicUsize = AtomicUsize::new(0);
    static LOST: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
    fn opener(_: &str, lost: Arc<AtomicBool>) -> Result<Opened, SoundError> {
        match OPENS.fetch_add(1, Ordering::SeqCst) {
            0 => fake(&CLOSED, &LOST, lost),
            _ => Err(SoundError::NoOutputDevice("none here".into())),
        }
    }
    let output = CpalOut::with_opener("", opener, LONG).expect("fake output");
    output.play(&[0.5; 500], RATE).expect("play");
    lose(&LOST);
    output.stop();
    assert!(!output.is_playing());
    wait_for("closed", || !output.is_open());
    assert!(!output.is_waiting());
}

#[test]
fn sound_follows_the_current_device_when_the_old_one_says_nothing() {
    static OPENS: AtomicUsize = AtomicUsize::new(0);
    /// The first one finds that the sound belongs elsewhere now.
    struct Silent(bool);
    impl Held for Silent {
        fn moved(&self) -> bool {
            self.0
        }
    }
    fn opener(_: &str, _: Arc<AtomicBool>) -> Result<Opened, SoundError> {
        let first = OPENS.fetch_add(1, Ordering::SeqCst) == 0;
        let queue = Arc::new(SampleQueue::new(RATE)?);
        Ok((Box::new(Silent(first)), queue, RATE))
    }
    let output = CpalOut::with_opener("", opener, LONG).expect("fake output");
    output.play(&[0.5; 500], RATE).expect("play");
    wait_for("the next device", || {
        output.shared.opened.load(Ordering::SeqCst) == 2
    });
    assert_eq!(output.queued(), Some(Duration::from_millis(500)));
}

/// The real devices of this PC, in silence: `cargo nextest run -p slimllm-sound real_ --run-ignored all`
#[test]
#[ignore = "needs a sound device"]
fn real_output_opens_again_and_again() {
    let host = cpal::default_host();
    println!("outputs: {:?}", output_device_names());
    let device = current_device::select(&host, Side::Output, "").expect("a device");
    println!("current: {}", current_device::name(&device));
    for _ in 0..20 {
        let lost = Arc::new(AtomicBool::new(false));
        let (stream, queue, rate) = open_stream("", lost.clone()).expect("opens");
        queue.push(&vec![0.0; rate as usize / 20]).expect("push");
        wait_for("the device takes the sound", || !queue.is_playing());
        assert!(!stream.moved() && !lost.load(Ordering::SeqCst));
    }
}

#[test]
fn a_device_that_cannot_open_is_reported_by_new() {
    fn opener(_: &str, _: Arc<AtomicBool>) -> Result<Opened, SoundError> {
        Err(SoundError::NoOutputDevice("none here".into()))
    }
    let error = CpalOut::with_opener("", opener, SHORT)
        .err()
        .expect("no device is an error");
    assert!(error.to_string().contains("none here"), "{error}");
}
