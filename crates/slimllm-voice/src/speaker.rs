//! The speech queue: streamed answer text in, spoken sentences out (task 8.24,
//! the design notes §3). One worker thread owns the speaking engine. Text arrives with a
//! request id; the code filter, sentence splitter and cleaner turn it into sentences; each is
//! synthesized and played in order. `stop()` takes effect at once from the calling thread:
//! it cancels the sentence being made, silences the output and drops everything queued and
//! everything still arriving for the answers it has seen.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::clean::{CodeFilter, clean_sentence};
use crate::sentences::SentenceSplitter;
use crate::traits::{AudioOut, Cancel, Tts, VoiceId};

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

/// Most sound handed to the output ahead of what is heard; well under what it can hold.
const MAX_QUEUED: Duration = Duration::from_secs(5);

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

struct Worker {
    tts: Box<dyn Tts>,
    out: Arc<dyn AudioOut>,
    voice: VoiceId,
    max_chars: usize,
    shared: Arc<Shared>,
    epoch: u64,
    request: u64,
    filter: CodeFilter,
    splitter: SentenceSplitter,
    queue: VecDeque<(u64, String)>,
    spoken_chars: usize,
}

impl Worker {
    fn new(
        tts: Box<dyn Tts>,
        out: Arc<dyn AudioOut>,
        voice: VoiceId,
        max_chars: usize,
        shared: Arc<Shared>,
    ) -> Self {
        Self {
            tts,
            out,
            voice,
            max_chars,
            shared,
            epoch: 0,
            request: 0,
            filter: CodeFilter::new(),
            splitter: SentenceSplitter::new(),
            queue: VecDeque::new(),
            spoken_chars: 0,
        }
    }

    fn run(mut self, rx: Receiver<Command>) {
        loop {
            loop {
                match rx.try_recv() {
                    Ok(command) => {
                        if !self.handle(command) {
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            self.sync_epoch();
            if let Some((request, sentence)) = self.queue.pop_front() {
                self.shared.working.store(true, Ordering::SeqCst);
                self.speak(request, &sentence);
                continue;
            }
            self.shared.working.store(false, Ordering::SeqCst);
            match rx.recv() {
                Ok(command) => {
                    if !self.handle(command) {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    }

    /// After a `stop()`, forget everything held locally.
    fn sync_epoch(&mut self) {
        let current = lock(&self.shared.state).epoch;
        if current != self.epoch {
            self.epoch = current;
            self.queue.clear();
            self.filter = CodeFilter::new();
            self.splitter.clear();
            self.spoken_chars = 0;
        }
    }

    fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::Shutdown => return false,
            Command::Voice(voice) => self.voice = voice,
            Command::Text {
                epoch,
                request,
                text,
            } => {
                if self.accept(epoch, request) {
                    let filtered = self.filter.push(&text);
                    self.feed(request, &filtered, false);
                }
            }
            Command::End { epoch, request } => {
                if self.accept(epoch, request) {
                    let rest = self.filter.finish();
                    self.feed(request, &rest, true);
                }
            }
        }
        self.shared.pending.fetch_sub(1, Ordering::SeqCst);
        true
    }

    /// Whether a command still counts; a newer request starts clean and replaces the old one.
    fn accept(&mut self, epoch: u64, request: u64) -> bool {
        self.sync_epoch();
        if epoch != self.epoch || request < self.request {
            return false;
        }
        if request > self.request {
            self.request = request;
            self.queue.clear();
            self.filter = CodeFilter::new();
            self.splitter.clear();
            self.spoken_chars = 0;
        }
        true
    }

    fn feed(&mut self, request: u64, text: &str, last: bool) {
        let mut sentences = self.splitter.push(text);
        if last {
            sentences.extend(self.splitter.finish());
        }
        for sentence in sentences {
            let cleaned = clean_sentence(&sentence);
            if cleaned.is_empty() || self.spoken_chars >= self.max_chars {
                continue;
            }
            let room = self.max_chars - self.spoken_chars;
            let cleaned = clip_to(&cleaned, room);
            self.spoken_chars += cleaned.chars().count() + 1;
            self.queue.push_back((request, cleaned));
        }
    }

    fn speak(&mut self, request: u64, sentence: &str) {
        let (epoch, cancel) = {
            let state = lock(&self.shared.state);
            (state.epoch, state.cancel.clone())
        };
        let shared = self.shared.clone();
        let out = self.out.clone();
        let rate = self.tts.sample_rate();
        let stale = move || {
            let state = lock(&shared.state);
            state.epoch != epoch || state.latest_request != request
        };
        let mut sink = |chunk: &[f32]| {
            // The model speaks faster than real time and the output drops the oldest sound
            // when full (heard as skipping ahead), so wait for room.
            while !cancel.is_set()
                && !stale()
                && out.is_playing()
                && out.queued().is_some_and(|queued| queued > MAX_QUEUED)
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            if cancel.is_set() || stale() {
                return;
            }
            if let Err(error) = out.play(chunk, rate) {
                tracing::warn!(%error, "voice output failed");
            }
        };
        let result = self
            .tts
            .synthesize(sentence, &self.voice, &cancel, &mut sink);
        if cancel.is_set() || lock(&self.shared.state).epoch != epoch {
            self.out.stop();
        }
        if let Err(error) = result {
            *lock(&self.shared.last_error) = Some(error.to_string());
            self.queue.clear();
        }
    }
}

/// At most `room` characters, cut at a space when there is one.
fn clip_to(text: &str, room: usize) -> String {
    if text.chars().count() <= room {
        return text.to_string();
    }
    let cut: String = text.chars().take(room).collect();
    match cut.rfind(' ') {
        Some(p) if p > 0 => cut[..p].to_string(),
        _ => cut,
    }
}

#[cfg(test)]
#[path = "speaker_tests.rs"]
mod tests;
