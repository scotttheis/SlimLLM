//! Deterministic output fake shared by sound and audio-worker tests.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::SoundError;
use crate::audio_out::AudioOut;

/// One chunk passed to [`FakeOut`], recorded in submission order.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayedChunk {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

#[derive(Default)]
struct FakeState {
    chunks: Vec<PlayedChunk>,
    pending: VecDeque<Option<Instant>>,
    stops: usize,
}

/// Fake playback that records calls and can be completed manually or on a timer.
pub struct FakeOut {
    state: Mutex<FakeState>,
    chunk_duration: Option<Duration>,
}

impl FakeOut {
    #[must_use]
    pub fn new() -> Self {
        Self::with_optional_chunk_duration(None)
    }

    #[must_use]
    pub fn with_chunk_duration(duration: Duration) -> Self {
        Self::with_optional_chunk_duration(Some(duration))
    }

    fn with_optional_chunk_duration(chunk_duration: Option<Duration>) -> Self {
        Self {
            state: Mutex::new(FakeState::default()),
            chunk_duration,
        }
    }

    pub fn played_chunks(&self) -> Vec<PlayedChunk> {
        self.lock_state().chunks.clone()
    }

    pub fn pending_chunks(&self) -> usize {
        let mut state = self.lock_state();
        Self::finish_expired(&mut state);
        state.pending.len()
    }

    pub fn stop_count(&self) -> usize {
        self.lock_state().stops
    }

    /// Marks all currently queued chunks as finished.
    pub fn finish_all(&self) {
        self.lock_state().pending.clear();
    }

    /// Marks the oldest currently queued chunk as finished.
    pub fn finish_one(&self) {
        self.lock_state().pending.pop_front();
    }

    fn lock_state(&self) -> MutexGuard<'_, FakeState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => {
                tracing::error!("fake audio output state was poisoned");
                poisoned.into_inner()
            }
        }
    }

    fn finish_expired(state: &mut FakeState) {
        let now = Instant::now();
        while matches!(state.pending.front(), Some(Some(deadline)) if *deadline <= now) {
            state.pending.pop_front();
        }
    }
}

impl Default for FakeOut {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioOut for FakeOut {
    fn play(&self, chunk: &[f32], sample_rate: u32) -> Result<(), SoundError> {
        if sample_rate == 0 {
            return Err(SoundError::InvalidInput(
                "sample rate must be greater than zero".into(),
            ));
        }
        if chunk.iter().any(|sample| !sample.is_finite()) {
            return Err(SoundError::InvalidInput(
                "samples must be finite numbers".into(),
            ));
        }
        let mut state = self.lock_state();
        Self::finish_expired(&mut state);
        state.chunks.push(PlayedChunk {
            samples: chunk.to_vec(),
            sample_rate,
        });
        if !chunk.is_empty() {
            let deadline = self
                .chunk_duration
                .and_then(|duration| Instant::now().checked_add(duration));
            state.pending.push_back(deadline);
        }
        Ok(())
    }

    fn stop(&self) {
        let mut state = self.lock_state();
        state.pending.clear();
        state.stops = state.stops.saturating_add(1);
    }

    fn is_playing(&self) -> bool {
        let mut state = self.lock_state();
        Self::finish_expired(&mut state);
        !state.pending.is_empty()
    }
}
