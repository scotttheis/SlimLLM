//! The thread that owns [`CpalOut`](crate::CpalOut)'s device stream. It opens the stream when
//! sound arrives and closes it after [`IDLE_CLOSE`] of silence or when the device reports an
//! error (15.5): an open stream kept the sound device busy, about 110 wake-ups a second, from
//! the first sound until the program ended, and an unplugged device left the queue full, so
//! playback never finished.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::SoundError;
use crate::output_queue::SampleQueue;

/// Silence after which the device stream is closed; the next sound opens it again.
pub const IDLE_CLOSE: Duration = Duration::from_secs(10);
/// How often an open stream checks for silence or a device error.
const CHECK: Duration = Duration::from_millis(500);

/// Opens and starts a stream: returns what keeps it alive, its queue and the device rate.
/// The flag is set by the stream's error callback.
pub(crate) type Opener =
    fn(&str, Arc<AtomicBool>) -> Result<(Box<dyn Any>, Arc<SampleQueue>, u32), SoundError>;

pub(crate) enum Control {
    Open(SyncSender<Result<(), SoundError>>),
    Shutdown,
}

pub(crate) struct OutState {
    pub(crate) queue: Arc<SampleQueue>,
    pub(crate) rate: u32,
    pub(crate) open: bool,
    /// Kept here so a stream opened again starts paused too.
    pub(crate) paused: bool,
    last_sound: Instant,
}

impl OutState {
    pub(crate) fn heard(&mut self) {
        self.last_sound = Instant::now();
    }
}

pub(crate) struct Shared {
    state: Mutex<OutState>,
    lost: Arc<AtomicBool>,
    /// Times a stream was opened (tests count reopenings).
    pub(crate) opened: std::sync::atomic::AtomicUsize,
}

impl Shared {
    pub(crate) fn new() -> Result<Self, SoundError> {
        Ok(Self {
            state: Mutex::new(OutState {
                queue: Arc::new(SampleQueue::new(1)?),
                rate: 1,
                open: false,
                paused: false,
                last_sound: Instant::now(),
            }),
            lost: Arc::new(AtomicBool::new(false)),
            opened: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, OutState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

pub(crate) fn run(
    device_name: &str,
    opener: Opener,
    idle_close: Duration,
    control: &Receiver<Control>,
    shared: &Shared,
) {
    let mut stream: Option<Box<dyn Any>> = None;
    loop {
        let message = if stream.is_some() {
            control.recv_timeout(CHECK)
        } else {
            control.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match message {
            Ok(Control::Open(reply)) => {
                let result = if stream.is_some() {
                    Ok(())
                } else {
                    open(device_name, opener, shared).map(|opened| stream = Some(opened))
                };
                let _ = reply.send(result);
            }
            Ok(Control::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                if should_close(shared, idle_close) {
                    drop(stream.take());
                }
            }
        }
    }
}

fn open(device_name: &str, opener: Opener, shared: &Shared) -> Result<Box<dyn Any>, SoundError> {
    shared.lost.store(false, Ordering::SeqCst);
    let (stream, queue, rate) = opener(device_name, shared.lost.clone())?;
    let mut state = shared.state();
    queue.set_paused(state.paused);
    state.queue = queue;
    state.rate = rate;
    state.open = true;
    state.heard();
    shared.opened.fetch_add(1, Ordering::SeqCst);
    Ok(stream)
}

/// Marks the stream closed (under the lock, so a `play` either finished pushing or will
/// reopen) when it has been silent long enough or the device failed.
fn should_close(shared: &Shared, idle_close: Duration) -> bool {
    let lost = shared.lost.load(Ordering::SeqCst);
    let mut state = shared.state();
    if state.queue.is_playing() && !lost {
        // Silence is counted from when the queue ran empty, not from the last push.
        state.heard();
        return false;
    }
    if !lost && state.last_sound.elapsed() < idle_close {
        return false;
    }
    if lost {
        tracing::warn!("audio output device failed; it is opened again for the next sound");
    }
    state.queue.clear();
    state.open = false;
    true
}
