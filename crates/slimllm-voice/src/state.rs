//! What the voice runtime tells the GUI: its state, and the events that carry changes
//! (the design notes §4). The state is always computed from a few plain flags, so two threads
//! reporting at once can never leave it inconsistent.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceState {
    Off,
    Loading,
    /// Loaded, with Listen switched off.
    Ready,
    Listening,
    Hearing,
    Transcribing,
    Speaking,
    Paused,
    Error(String),
}

/// Why listening is held back while the app is busy with something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReason {
    Answering,
    Dialog,
    Typing,
}

impl PauseReason {
    fn bit(self) -> u8 {
        match self {
            Self::Answering => 1,
            Self::Dialog => 2,
            Self::Typing => 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum VoiceEvent {
    State(VoiceState),
    /// Microphone loudness, 0.0 to 1.0, a few times a second while listening.
    MicLevel(f32),
    /// A finished, usable utterance.
    Transcript(String),
    Error(String),
}

#[derive(Default)]
struct Flags {
    off: bool,
    loading: bool,
    error: Option<String>,
    listen: bool,
    hearing: bool,
    transcribing: bool,
    speaking: bool,
    paused: u8,
}

pub(crate) struct Hub {
    events: Sender<VoiceEvent>,
    wake: Box<dyn Fn() + Send + Sync>,
    flags: Mutex<(Flags, VoiceState)>,
    pub(crate) live_threads: AtomicUsize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn compute(f: &Flags) -> VoiceState {
    if f.off {
        VoiceState::Off
    } else if let Some(error) = &f.error {
        VoiceState::Error(error.clone())
    } else if f.loading {
        VoiceState::Loading
    } else if f.speaking {
        VoiceState::Speaking
    } else if !f.listen {
        VoiceState::Ready
    } else if f.paused != 0 {
        VoiceState::Paused
    } else if f.transcribing {
        VoiceState::Transcribing
    } else if f.hearing {
        VoiceState::Hearing
    } else {
        VoiceState::Listening
    }
}

impl Hub {
    pub(crate) fn new(events: Sender<VoiceEvent>, wake: Box<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(Self {
            events,
            wake,
            flags: Mutex::new((
                Flags {
                    off: true,
                    ..Flags::default()
                },
                VoiceState::Off,
            )),
            live_threads: AtomicUsize::new(0),
        })
    }

    pub(crate) fn send(&self, event: VoiceEvent) {
        let _ = self.events.send(event);
        (self.wake)();
    }

    /// Changes some flags and announces the new state if it differs from the last one.
    pub(crate) fn update(&self, change: impl FnOnce(&mut FlagsMut<'_>)) {
        let announce = {
            let mut guard = lock(&self.flags);
            change(&mut FlagsMut(&mut guard.0));
            let state = compute(&guard.0);
            if state == guard.1 {
                None
            } else {
                guard.1 = state.clone();
                Some(state)
            }
        };
        if let Some(state) = announce {
            self.send(VoiceEvent::State(state));
        }
    }

    pub(crate) fn state(&self) -> VoiceState {
        lock(&self.flags).1.clone()
    }

    pub(crate) fn is_paused(&self) -> bool {
        lock(&self.flags).0.paused != 0
    }

    pub(crate) fn thread_guard(self: &Arc<Self>) -> ThreadGuard {
        self.live_threads.fetch_add(1, Ordering::SeqCst);
        ThreadGuard(self.clone())
    }
}

/// Counts a running worker thread for as long as it lives (tests check it returns to zero).
pub(crate) struct ThreadGuard(Arc<Hub>);

impl Drop for ThreadGuard {
    fn drop(&mut self) {
        self.0.live_threads.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The only way to change the flags (keeps them private to this module).
pub(crate) struct FlagsMut<'a>(&'a mut Flags);

impl FlagsMut<'_> {
    pub(crate) fn off(&mut self, on: bool) {
        self.0.off = on;
    }
    pub(crate) fn loading(&mut self, on: bool) {
        self.0.loading = on;
    }
    pub(crate) fn error(&mut self, message: Option<String>) {
        self.0.error = message;
    }
    pub(crate) fn listen(&mut self, on: bool) {
        self.0.listen = on;
        if !on {
            self.0.hearing = false;
            self.0.transcribing = false;
        }
    }
    pub(crate) fn hearing(&mut self, on: bool) {
        self.0.hearing = on;
    }
    pub(crate) fn transcribing(&mut self, on: bool) {
        self.0.transcribing = on;
    }
    pub(crate) fn speaking(&mut self, on: bool) {
        self.0.speaking = on;
    }
    pub(crate) fn pause(&mut self, reason: PauseReason, on: bool) {
        if on {
            self.0.paused |= reason.bit();
        } else {
            self.0.paused &= !reason.bit();
        }
    }
}
