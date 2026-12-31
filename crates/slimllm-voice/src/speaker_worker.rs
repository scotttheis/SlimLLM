//! The speaker's worker thread: from arriving text to sentences, sound, and which sound is
//! heard when.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use super::{Command, Shared, lock};
use crate::clean::{CodeFilter, clean_sentence};
use crate::lips::{Cue, LipReader};
use crate::sentences::SentenceSplitter;
use crate::traits::{AudioOut, Tts, VoiceId};

/// Most sound handed to the output ahead of what is heard; well under what it can hold.
const MAX_QUEUED: Duration = Duration::from_secs(5);
/// How long to wait before trying an output again that took nothing.
const TRY_AGAIN: Duration = Duration::from_millis(500);

pub(super) struct Worker {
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
    /// Finds the sounds in the speech; made with the first sentence.
    reader: Option<LipReader>,
}

impl Worker {
    pub(super) fn new(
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
            reader: None,
        }
    }

    pub(super) fn run(mut self, rx: Receiver<Command>) {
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
            Command::Voice(voice) => {
                self.voice = voice;
                if let Some(reader) = &mut self.reader {
                    reader.new_voice();
                }
            }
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
        if self.reader.is_none() {
            // Speech without a moving mouth is better than none.
            let reader = LipReader::new();
            self.reader = reader
                .inspect_err(|error| tracing::warn!(%error, "no lip sync"))
                .ok();
        }
        if let Some(reader) = &mut self.reader {
            reader.begin(sentence, rate);
        }
        lock(&self.shared.lips).begin();
        let shared = self.shared.clone();
        let reader = &mut self.reader;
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
            // Without an output (a headset unplugged) the speech waits here for one, instead
            // of running on unheard. Stop, or a newer answer, ends the wait.
            let mut told = false;
            loop {
                let failed = {
                    let mut track = lock(&shared.lips);
                    let played = out.play(chunk, rate);
                    if played.is_ok() {
                        track.gave(chunk.len(), rate);
                    }
                    played.err()
                };
                let Some(error) = failed else { break };
                if !told {
                    tracing::warn!(%error, "voice output failed; waiting for one");
                    *lock(&shared.last_error) = Some(error.to_string());
                    told = true;
                }
                std::thread::sleep(TRY_AGAIN);
                if cancel.is_set() || stale() {
                    return;
                }
            }
            if let Some(reader) = reader {
                let cues = reader.push(chunk);
                set_lips(&shared, epoch, cues);
            }
        };
        let result = self
            .tts
            .synthesize(sentence, &self.voice, &cancel, &mut sink);
        if let Some(reader) = &mut self.reader {
            let cues = reader.finish();
            set_lips(&self.shared, epoch, cues);
        }
        if cancel.is_set() || lock(&self.shared.state).epoch != epoch {
            self.out.stop();
            lock(&self.shared.lips).clear();
        }
        if let Err(error) = result {
            *lock(&self.shared.last_error) = Some(error.to_string());
            self.queue.clear();
        }
    }
}

/// Tells which sounds were handed over, unless they were stopped since.
fn set_lips(shared: &Shared, epoch: u64, cues: Vec<Cue>) {
    let state = lock(&shared.state);
    if state.epoch == epoch {
        lock(&shared.lips).set(cues);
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
