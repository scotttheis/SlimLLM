//! The speech queue: streamed answer text in, spoken sentences out (task 8.24,
//! the design notes §3). One worker thread owns the speaking engine. Text arrives with a
//! request id; the code filter, sentence splitter and cleaner turn it into sentences; each is
//! synthesized and played in order. `stop()` takes effect at once from the calling thread:
//! it cancels the sentence being made, silences the output and drops everything queued and
//! everything still arriving for the answers it has seen.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use crate::lips::Cue;
use crate::lips::track::Track;
use crate::traits::{AudioOut, Cancel, Tts, VoiceId};

#[path = "speaker_worker.rs"]
mod worker;

use worker::Worker;

/// Where a piece of text came from. Only the assistant's own words are ever spoken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechKind {
    Assistant,
    ToolCall,
    ToolResult,
    Resource,
    ServerPrompt,
}

enum Command {
    Text {
        epoch: u64,
        request: u64,
        text: String,
    },
    End {
        epoch: u64,
        request: u64,
    },
    Voice(VoiceId),
    Shutdown,
}

struct State {
    epoch: u64,
    cancel: Cancel,
    latest_request: u64,
    /// Requests up to this id were stopped; their text is dropped on arrival.
    stopped_through: u64,
    paused: bool,
}

struct Shared {
    state: Mutex<State>,
    pending: AtomicUsize,
    working: AtomicBool,
    last_error: Mutex<Option<String>>,
    /// Which sounds were handed to the output.
    lips: Mutex<Track>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct Speaker {
    tx: Sender<Command>,
    shared: Arc<Shared>,
    out: Arc<dyn AudioOut>,
    worker: Option<JoinHandle<()>>,
}

impl Speaker {
    /// Starts the worker. `max_chars` is the most that is spoken for one answer
    /// (`[voice] max_speak_chars`).
    pub fn start(
        tts: Box<dyn Tts>,
        out: Arc<dyn AudioOut>,
        voice: VoiceId,
        max_chars: usize,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                epoch: 0,
                cancel: Cancel::new(),
                latest_request: 0,
                stopped_through: 0,
                paused: false,
            }),
            pending: AtomicUsize::new(0),
            working: AtomicBool::new(false),
            last_error: Mutex::new(None),
            lips: Mutex::default(),
        });
        let (tx, rx) = mpsc::channel();
        let worker = Worker::new(tts, out.clone(), voice, max_chars, shared.clone());
        let handle = std::thread::Builder::new()
            .name("slimllm-voice-speaker".into())
            .spawn(move || worker.run(rx))
            .ok();
        Self {
            tx,
            shared,
            out,
            worker: handle,
        }
    }

    /// More text of answer `request`. Anything that is not the assistant's own text, text of a
    /// request older than one already seen, and text of a stopped request is ignored.
    pub fn speak_delta(&self, request: u64, kind: SpeechKind, text: &str) {
        if kind != SpeechKind::Assistant || text.is_empty() {
            return;
        }
        self.send(request, |epoch| Command::Text {
            epoch,
            request,
            text: text.to_string(),
        });
    }

    /// The answer is complete: speak whatever is left.
    pub fn end_answer(&self, request: u64) {
        self.send(request, |epoch| Command::End { epoch, request });
    }

    fn send(&self, request: u64, make: impl FnOnce(u64) -> Command) {
        let mut state = lock(&self.shared.state);
        if request <= state.stopped_through || request < state.latest_request {
            return;
        }
        // A newer answer replaces one that was left paused.
        if state.paused && request > state.latest_request {
            state.paused = false;
            self.out.stop();
            self.out.set_paused(false);
            lock(&self.shared.lips).clear();
        }
        state.latest_request = request;
        self.shared.pending.fetch_add(1, Ordering::SeqCst);
        if self.tx.send(make(state.epoch)).is_err() {
            self.shared.pending.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// Silence now: cancels the sentence being made, empties the queue and the speakers, and
    /// drops the rest of every answer seen so far. A later (higher) request id speaks normally.
    pub fn stop(&self) {
        {
            let mut state = lock(&self.shared.state);
            state.stopped_through = state.latest_request;
            state.epoch += 1;
            state.cancel.set();
            state.cancel = Cancel::new();
            state.paused = false;
        }
        self.out.stop();
        self.out.set_paused(false);
        lock(&self.shared.lips).clear();
    }

    /// Holds the speech where it is, or carries on.
    pub fn set_paused(&self, paused: bool) {
        lock(&self.shared.state).paused = paused;
        self.out.set_paused(paused);
    }

    pub fn set_voice(&self, voice: VoiceId) {
        self.shared.pending.fetch_add(1, Ordering::SeqCst);
        if self.tx.send(Command::Voice(voice)).is_err() {
            self.shared.pending.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// True while anything is waiting, being made or still playing (the half-duplex gate).
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.shared.pending.load(Ordering::SeqCst) > 0
            || self.shared.working.load(Ordering::SeqCst)
            || self.out.is_playing()
    }

    /// The sounds heard around now, timed from now, for a mouth to follow. Empty when nothing
    /// is heard: silent, stopped, paused, or no device to hear it on.
    #[must_use]
    pub fn lips(&self) -> Vec<Cue> {
        if lock(&self.shared.state).paused || self.out.is_waiting() {
            return Vec::new();
        }
        // The track stays locked while the output is asked, so that both tell the same moment.
        let mut track = lock(&self.shared.lips);
        let queued = self.out.queued();
        queued.map_or_else(Vec::new, |queued| track.around(queued))
    }

    /// The last speaking error, if any (for the GUI's state line). Reading clears it.
    #[must_use]
    pub fn take_error(&self) -> Option<String> {
        lock(&self.shared.last_error).take()
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.stop();
        let _ = self.tx.send(Command::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
#[path = "speaker_tests.rs"]
mod tests;
