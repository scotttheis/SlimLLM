//! `MicCapture` with fake microphones: it moves to the next one by itself.

use std::sync::atomic::AtomicUsize;
use std::time::Instant;

use super::*;

/// A microphone hearing one steady level until it is unplugged.
struct Mic(Arc<AtomicBool>);

impl Held for Mic {}

impl Drop for Mic {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn mic(level: f32, rate: u32) -> (Box<dyn Held>, Source) {
    let queue = Arc::new(InputQueue::new(rate as usize));
    let gone = Arc::new(AtomicBool::new(false));
    let (feed, ended) = (queue.clone(), gone.clone());
    thread::spawn(move || {
        while !ended.load(Ordering::SeqCst) {
            feed.push(&vec![level; rate as usize / 100]);
            thread::sleep(Duration::from_millis(5));
        }
    });
    (Box::new(Mic(gone)), (queue, rate))
}

#[test]
fn a_changed_microphone_is_followed_with_silence_in_between() {
    static OPENS: AtomicUsize = AtomicUsize::new(0);
    static LOST: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
    fn opener(_: &str, lost: Arc<AtomicBool>) -> Result<(Box<dyn Held>, Source), SoundError> {
        *LOST.lock().unwrap() = Some(lost);
        match OPENS.fetch_add(1, Ordering::SeqCst) {
            0 => Ok(mic(0.25, 48_000)),
            1 | 2 => Err(SoundError::NoInputDevice("changing".into())),
            _ => Ok(mic(0.75, 44_100)),
        }
    }
    let (tx, rx) = mpsc::channel();
    let mut capture = MicCapture::with_opener("", opener, move |frame| tx.send(frame[256]).is_ok())
        .expect("opens");
    let hear = |what: &str, level: f32| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while (rx.recv_timeout(Duration::from_secs(2)).expect(what) - level).abs() > 0.02 {
            assert!(Instant::now() < deadline, "never heard {what}");
        }
    };
    hear("the first microphone", 0.25);
    LOST.lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .store(true, Ordering::SeqCst);
    hear("silence", 0.0);
    hear("the second microphone", 0.75);
    assert!(!capture.is_lost());
    capture.stop();
}

#[test]
fn no_microphone_at_the_start_is_an_error() {
    let opener: Opener = |_, _| Err(SoundError::NoInputDevice("none here".into()));
    let error = MicCapture::with_opener("", opener, |_| true).err();
    assert!(error.unwrap().to_string().contains("none here"));
}
