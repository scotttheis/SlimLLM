//! The thread that owns [`CpalOut`](crate::CpalOut)'s device stream. It opens the stream when
//! sound arrives and closes it after [`IDLE_CLOSE`] of silence (15.5): an open stream kept the
//! sound device busy, about 110 wake-ups a second, from the first sound until the program
//! ended. When the device goes away or the system picks another one (a headset plugged in or
//! out), the stream opens again there and the sound carries on where it was.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::SoundError;
use crate::current_device::Held;
use crate::output_queue::SampleQueue;
use crate::resample::resample_mono;

/// Silence after which the device stream is closed; the next sound opens it again.
pub const IDLE_CLOSE: Duration = Duration::from_secs(10);
/// How often an open stream checks for silence or a changed device.
const CHECK: Duration = Duration::from_millis(100);
/// How often an open stream asks whether the sound belongs on another device now.
const FOLLOW: Duration = Duration::from_secs(1);

/// Opens and starts a stream: returns what keeps it alive, its queue and the device rate.
/// The flag is set by the stream's error callback.
pub(crate) type Opener =
    fn(&str, Arc<AtomicBool>) -> Result<(Box<dyn Held>, Arc<SampleQueue>, u32), SoundError>;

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
    /// The device went away and its sound waits for the next one.
    pub(crate) waiting: bool,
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
                waiting: false,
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

/// How long an open stream may be silent, and how long to look for another device.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) idle_close: Duration,
    pub(crate) give_up: Duration,
}

pub(crate) const LIMITS: Limits = Limits {
    idle_close: IDLE_CLOSE,
    // A headset may stay unplugged for a while; Stop ends the wait at once.
    give_up: Duration::from_secs(600),
};

pub(crate) fn run(
    device_name: &str,
    opener: Opener,
    limits: Limits,
    control: &Receiver<Control>,
    shared: &Shared,
) {
    let mut stream: Option<Box<dyn Held>> = None;
    let mut followed = Instant::now();
    // Since when the device is gone while its sound waits for the next one.
    let mut gone: Option<Instant> = None;
    loop {
        let message = if stream.is_some() || gone.is_some() {
            control.recv_timeout(CHECK)
        } else {
            control.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match message {
            Ok(Control::Open(reply)) => {
                let result = if stream.is_some() || gone.is_some() {
                    Ok(())
                } else {
                    open(device_name, opener, shared).map(|opened| stream = Some(opened))
                };
                let _ = reply.send(result);
            }
            Ok(Control::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                let mut lost = shared.lost.load(Ordering::SeqCst);
                if !lost && followed.elapsed() >= FOLLOW {
                    lost = stream.as_ref().is_some_and(|stream| stream.moved());
                    followed = Instant::now();
                }
                if stream.is_some() && lost {
                    tracing::warn!("the audio output changed; moving to the current device");
                    shared.state().waiting = true;
                    // Dropped first, so nothing takes from the queue while it moves.
                    drop(stream.take());
                    gone = Some(Instant::now());
                }
                if let Some(since) = gone {
                    if close_if_silent(shared, Duration::ZERO) {
                        shared.state().waiting = false;
                        gone = None;
                        continue;
                    }
                    match open(device_name, opener, shared) {
                        Ok(opened) => {
                            stream = Some(opened);
                            gone = None;
                        }
                        Err(error) if since.elapsed() >= limits.give_up => {
                            tracing::warn!(%error, "no audio output came back");
                            let mut state = shared.state();
                            state.queue.clear();
                            state.open = false;
                            state.waiting = false;
                            gone = None;
                        }
                        // The system may still be busy changing devices.
                        Err(error) => tracing::debug!(%error, "no audio output yet"),
                    }
                } else if close_if_silent(shared, limits.idle_close) {
                    drop(stream.take());
                }
            }
        }
    }
}

/// Opens the device. Sound still waiting from the one before it carries on here.
fn open(device_name: &str, opener: Opener, shared: &Shared) -> Result<Box<dyn Held>, SoundError> {
    shared.lost.store(false, Ordering::SeqCst);
    let (stream, queue, rate) = opener(device_name, shared.lost.clone())?;
    let mut state = shared.state();
    queue.set_paused(state.paused);
    let waiting = state.queue.take();
    if !waiting.is_empty() {
        match resample_mono(&waiting, state.rate, rate) {
            Ok(samples) => queue.push(&samples)?,
            Err(error) => tracing::warn!(%error, "sound was lost while changing devices"),
        }
    }
    state.queue = queue;
    state.rate = rate;
    state.open = true;
    state.waiting = false;
    state.heard();
    shared.opened.fetch_add(1, Ordering::SeqCst);
    Ok(stream)
}

/// Marks the stream closed (under the lock, so a `play` either finished pushing or will
/// reopen) when it has been silent for `limit`.
fn close_if_silent(shared: &Shared, limit: Duration) -> bool {
    let mut state = shared.state();
    if state.queue.is_playing() {
        // Silence is counted from when the queue ran empty, not from the last push.
        state.heard();
        return false;
    }
    if state.last_sound.elapsed() < limit {
        return false;
    }
    state.open = false;
    true
}
