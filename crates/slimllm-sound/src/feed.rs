//! The bounded-ahead feeder shared by the file player and the live player: chunking, pause
//! and the commands that arrive while sound is being fed.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::Duration;

use crate::audio_out::{AudioOut, should_wait};
use crate::{PlayEvent, SoundError};

const CHUNK_MS: u64 = 150;
pub(crate) const POLL: Duration = Duration::from_millis(10);

#[derive(Default)]
pub(crate) struct PauseState {
    pub(crate) paused: bool,
    /// Asked to pause; it takes effect once the queued sound has played.
    pub(crate) requested: bool,
}

impl PauseState {
    pub(crate) fn pause(&mut self) {
        if !self.paused {
            self.requested = true;
        }
    }

    pub(crate) fn resume(&mut self, events: &Sender<PlayEvent>) {
        if self.paused {
            self.paused = false;
            let _ = events.send(PlayEvent::Resumed);
        } else {
            self.requested = false;
        }
    }

    pub(crate) fn settle(&mut self, output: &dyn AudioOut, events: &Sender<PlayEvent>) {
        if self.requested && !output.is_playing() {
            self.requested = false;
            self.paused = true;
            let _ = events.send(PlayEvent::Paused);
        }
    }
}

/// A player's own command type.
pub(crate) trait Command: Sized {
    /// What makes the player leave the sound it is feeding.
    type Interrupt;
    fn apply(self, pause: &mut PauseState, events: &Sender<PlayEvent>) -> Option<Self::Interrupt>;
    /// The interrupt for a player whose handle is gone.
    fn closed() -> Self::Interrupt;
}

pub(crate) enum FeedResult<I> {
    Complete,
    Interrupted(I),
    Failed(SoundError),
}

pub(crate) struct Feeder<'a, C> {
    pub(crate) output: &'a dyn AudioOut,
    pub(crate) commands: &'a Receiver<C>,
    pub(crate) events: &'a Sender<PlayEvent>,
    pub(crate) feed_gate: &'a Mutex<()>,
    pub(crate) generation: &'a AtomicU64,
}

impl<C: Command> Feeder<'_, C> {
    /// Feeds `frames` of `data` (silence when `None`) while `generation` is current.
    /// `on_first_chunk` runs once the first sound is with the output.
    pub(crate) fn feed_segment(
        &self,
        data: Option<&[f32]>,
        frames: usize,
        sample_rate: u32,
        generation: u64,
        pause: &mut PauseState,
        mut on_first_chunk: impl FnMut(),
    ) -> FeedResult<C::Interrupt> {
        if frames == 0 {
            on_first_chunk();
            return FeedResult::Complete;
        }
        let rate_frames = (sample_rate as usize).max(1);
        let chunk_frames = ((u64::from(sample_rate) * CHUNK_MS / 1_000)
            .max(1)
            .min(usize::MAX as u64)) as usize;
        let mut cursor = 0;

        while cursor < frames {
            if let Some(interrupt) = self.wait_until_ready(pause) {
                return FeedResult::Interrupted(interrupt);
            }
            let group_end = cursor.saturating_add(rate_frames).min(frames);
            while cursor < group_end {
                if let Some(interrupt) = self.wait_until_ready(pause) {
                    return FeedResult::Interrupted(interrupt);
                }
                let end = cursor.saturating_add(chunk_frames).min(group_end);
                let silence;
                let chunk = match data {
                    Some(samples) => &samples[cursor..end],
                    None => {
                        silence = vec![0.0; end - cursor];
                        &silence
                    }
                };
                match self.push_chunk(generation, chunk, sample_rate) {
                    Ok(true) => {
                        if cursor == 0 {
                            on_first_chunk();
                        }
                        cursor = end;
                    }
                    Ok(false) => continue,
                    Err(error) => return FeedResult::Failed(error),
                }
            }
            // Inside a segment, refill before the device runs dry; drain at its end so line
            // events and the pause keep their timing.
            if let Some(interrupt) = self.wait_for_room(pause, cursor >= frames) {
                return FeedResult::Interrupted(interrupt);
            }
        }
        FeedResult::Complete
    }

    fn push_chunk(
        &self,
        generation: u64,
        samples: &[f32],
        sample_rate: u32,
    ) -> Result<bool, SoundError> {
        let _guard = match self.feed_gate.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if self.generation.load(Ordering::Acquire) != generation {
            return Ok(false);
        }
        self.output.play(samples, sample_rate)?;
        Ok(true)
    }

    /// Applies every command already waiting.
    pub(crate) fn receive(&self, pause: &mut PauseState) -> Option<C::Interrupt> {
        loop {
            match self.commands.try_recv() {
                Ok(command) => {
                    if let Some(interrupt) = command.apply(pause, self.events) {
                        return Some(interrupt);
                    }
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => return Some(C::closed()),
            }
        }
    }

    /// Waits up to one poll for a command and applies it.
    pub(crate) fn wait_command(&self, pause: &mut PauseState) -> Option<C::Interrupt> {
        match self.commands.recv_timeout(POLL) {
            Ok(command) => command.apply(pause, self.events),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(C::closed()),
        }
    }

    /// Returns once nothing asks for a pause.
    pub(crate) fn wait_until_ready(&self, pause: &mut PauseState) -> Option<C::Interrupt> {
        loop {
            if let Some(interrupt) = self.receive(pause) {
                return Some(interrupt);
            }
            if !pause.paused && !pause.requested {
                return None;
            }
            pause.settle(self.output, self.events);
            if let Some(interrupt) = self.wait_command(pause) {
                return Some(interrupt);
            }
        }
    }

    fn wait_for_room(&self, pause: &mut PauseState, drain: bool) -> Option<C::Interrupt> {
        while should_wait(self.output, drain) || pause.requested {
            if let Some(interrupt) = self.receive(pause) {
                return Some(interrupt);
            }
            pause.settle(self.output, self.events);
            let interrupt = if pause.paused {
                self.wait_until_ready(pause)
            } else if should_wait(self.output, drain) || pause.requested {
                self.wait_command(pause)
            } else {
                None
            };
            if interrupt.is_some() {
                return interrupt;
            }
        }
        None
    }
}

pub(crate) fn gap_length(sample_rate: u32, gap_ms: u32) -> usize {
    let frames = (u64::from(sample_rate) * u64::from(gap_ms) + 500) / 1_000;
    frames.min(usize::MAX as u64) as usize
}
