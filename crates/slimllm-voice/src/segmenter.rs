//! Cuts the microphone stream into utterances (task 8.25, the design notes §3, Hands-free).
//!
//! Every 512-sample frame (32 ms at 16 kHz) is scored by the VAD. While idle the last 300 ms
//! are kept as pre-roll so the first syllable is not clipped. Speech starts an utterance; it
//! ends after `silence_ms` of silence, or is cut at `max_utterance_secs`. An utterance with
//! less than `min_speech_ms` of actual speech is thrown away. `reset()` is the gate reset: it
//! drops any half-heard utterance and the pre-roll and clears the VAD, so nothing the speakers
//! played can leak into the next utterance.

use std::collections::VecDeque;

use slimllm_core::voice_config::VoiceConfig;

use crate::traits::{FRAME_SAMPLES, INPUT_RATE, Vad};

/// Pre-roll kept before the first speech frame.
pub const PRE_ROLL_MS: u32 = 300;
/// Silence kept at the end of an utterance (the rest of the wait is trimmed).
const TAIL_KEEP_MS: u32 = 160;

#[derive(Clone, Debug, PartialEq)]
pub enum SegmentEvent {
    /// Speech began (the GUI shows "hearing").
    Started,
    /// A finished utterance: 16 kHz mono samples, pre-roll included.
    Finished(Vec<f32>),
    /// Heard something, but with less than `min_speech_ms` of speech.
    TooShort,
}

#[derive(Clone, Debug)]
pub struct SegmenterSettings {
    pub threshold: f32,
    pub silence_ms: u32,
    pub min_speech_ms: u32,
    pub max_utterance_secs: u32,
}

impl SegmenterSettings {
    #[must_use]
    pub fn from_config(config: &VoiceConfig) -> Self {
        Self {
            threshold: config.vad_threshold,
            silence_ms: config.silence_ms,
            min_speech_ms: config.min_speech_ms,
            max_utterance_secs: config.max_utterance_secs,
        }
    }
}

fn frames_for(ms: u32) -> usize {
    let samples = u64::from(ms) * u64::from(INPUT_RATE) / 1000;
    samples.div_ceil(FRAME_SAMPLES as u64) as usize
}

pub struct Segmenter {
    settings: SegmenterSettings,
    pre_roll: VecDeque<[f32; FRAME_SAMPLES]>,
    pre_roll_frames: usize,
    active: Option<Vec<f32>>,
    speech_frames: usize,
    silence_frames: usize,
}

impl Segmenter {
    #[must_use]
    pub fn new(settings: SegmenterSettings) -> Self {
        Self {
            settings,
            pre_roll: VecDeque::new(),
            pre_roll_frames: frames_for(PRE_ROLL_MS),
            active: None,
            speech_frames: 0,
            silence_frames: 0,
        }
    }

    /// True while an utterance is being heard.
    #[must_use]
    pub fn is_hearing(&self) -> bool {
        self.active.is_some()
    }

    /// The gate reset: forget the open utterance and the pre-roll, and reset the VAD.
    pub fn reset(&mut self, vad: &mut dyn Vad) {
        self.pre_roll.clear();
        self.active = None;
        self.speech_frames = 0;
        self.silence_frames = 0;
        vad.reset();
    }

    pub fn feed(
        &mut self,
        frame: &[f32; FRAME_SAMPLES],
        vad: &mut dyn Vad,
    ) -> Option<SegmentEvent> {
        let speech = vad.speech_prob(frame) >= self.settings.threshold;
        let Some(samples) = self.active.as_mut() else {
            return self.feed_idle(frame, speech);
        };
        samples.extend_from_slice(frame);
        if speech {
            self.speech_frames += 1;
            self.silence_frames = 0;
        } else {
            self.silence_frames += 1;
        }
        let silent_long_enough = self.silence_frames >= frames_for(self.settings.silence_ms);
        let too_long =
            samples.len() >= self.settings.max_utterance_secs as usize * INPUT_RATE as usize;
        if silent_long_enough || too_long {
            return Some(self.finish());
        }
        None
    }

    /// The input ended (a file ran out): finish any utterance still open.
    pub fn flush(&mut self) -> Option<SegmentEvent> {
        self.active.is_some().then(|| self.finish())
    }

    fn feed_idle(&mut self, frame: &[f32; FRAME_SAMPLES], speech: bool) -> Option<SegmentEvent> {
        if !speech {
            self.pre_roll.push_back(*frame);
            while self.pre_roll.len() > self.pre_roll_frames {
                self.pre_roll.pop_front();
            }
            return None;
        }
        let mut samples: Vec<f32> = self.pre_roll.drain(..).flatten().collect();
        samples.extend_from_slice(frame);
        self.active = Some(samples);
        self.speech_frames = 1;
        self.silence_frames = 0;
        Some(SegmentEvent::Started)
    }

    fn finish(&mut self) -> SegmentEvent {
        let mut samples = self.active.take().unwrap_or_default();
        let speech_ms =
            self.speech_frames as u64 * FRAME_SAMPLES as u64 * 1000 / u64::from(INPUT_RATE);
        let silent_frames = self.silence_frames;
        self.speech_frames = 0;
        self.silence_frames = 0;
        if speech_ms < u64::from(self.settings.min_speech_ms) {
            return SegmentEvent::TooShort;
        }
        let drop_frames = silent_frames.saturating_sub(frames_for(TAIL_KEEP_MS));
        samples.truncate(samples.len().saturating_sub(drop_frames * FRAME_SAMPLES));
        SegmentEvent::Finished(samples)
    }
}

#[cfg(test)]
#[path = "segmenter_tests.rs"]
mod tests;
