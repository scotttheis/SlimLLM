//! Finds where each sound of a known sentence is in the speech (the Viterbi method), one
//! frame at a time, so the answer is there while the sentence is still being made.

use super::SILENCE;
use super::features::Frame;
use super::model::{Model, PARTS, STATES};

/// A sound from frame `start` up to, not including, `end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub sound: u8,
    pub start: usize,
    pub end: usize,
}

/// How a place in the sentence was reached.
#[derive(Clone, Copy)]
enum From {
    Same,
    Previous,
    /// Over the silence before it.
    Over,
}

pub struct Aligner {
    /// The sentence, with a silence that may be left out around every word.
    sounds: Vec<u8>,
    /// The best way to each place (a part of a sound) at the newest frame.
    best: Vec<f32>,
    /// For every frame, how each place was reached.
    steps: Vec<Vec<From>>,
}

impl Aligner {
    #[must_use]
    pub fn new(words: &[Vec<u8>]) -> Self {
        let mut sounds = vec![SILENCE];
        for word in words.iter().filter(|word| !word.is_empty()) {
            sounds.extend(word);
            sounds.push(SILENCE);
        }
        Self {
            best: vec![f32::NEG_INFINITY; sounds.len() * PARTS],
            sounds,
            steps: Vec::new(),
        }
    }

    fn state(&self, place: usize) -> usize {
        usize::from(self.sounds[place / PARTS]) * PARTS + place % PARTS
    }

    /// The place just before the silence that ends before `place`, if there is one.
    fn over(&self, place: usize) -> Option<usize> {
        let sound = place / PARTS;
        let skips = place.is_multiple_of(PARTS) && sound >= 2 && self.sounds[sound - 1] == SILENCE;
        skips.then(|| (sound - 1) * PARTS - 1)
    }

    pub fn push(&mut self, model: &Model, frame: &Frame) {
        let mut fits = [f32::NAN; STATES];
        let first = self.steps.is_empty();
        let mut best = vec![f32::NEG_INFINITY; self.best.len()];
        let mut steps = vec![From::Same; self.best.len()];
        for place in 0..best.len() {
            let (mut reached, mut from) = (self.best[place], From::Same);
            if first {
                // It starts with the silence, or right after it.
                reached = if place == 0 || place == PARTS {
                    0.0
                } else {
                    f32::NEG_INFINITY
                };
            } else if place > 0 {
                if self.best[place - 1] > reached {
                    (reached, from) = (self.best[place - 1], From::Previous);
                }
                if let Some(over) = self.over(place)
                    && self.best[over] > reached
                {
                    (reached, from) = (self.best[over], From::Over);
                }
            }
            if reached == f32::NEG_INFINITY {
                continue;
            }
            let state = self.state(place);
            if fits[state].is_nan() {
                fits[state] = model.fit(state, frame);
            }
            best[place] = reached + fits[state];
            steps[place] = from;
        }
        self.best = best;
        self.steps.push(steps);
    }

    /// For every frame so far, the place in the sentence it belongs to. `whole`: the sentence
    /// is complete, so it ends with its last sound.
    #[must_use]
    pub fn places(&self, whole: bool) -> Vec<usize> {
        let end = self.best.len();
        let last_sound = end.saturating_sub(PARTS + 1);
        let ends = [last_sound, end - 1];
        let better = |a: &usize, b: &usize| self.best[*a].total_cmp(&self.best[*b]);
        let reached = |place: &usize| self.best[*place] > f32::NEG_INFINITY;
        let known = ends.into_iter().filter(reached).max_by(better);
        let Some(mut place) = known.filter(|_| whole).or((0..end).max_by(better)) else {
            return Vec::new();
        };
        let mut places = vec![0; self.steps.len()];
        for (at, steps) in self.steps.iter().enumerate().rev() {
            places[at] = place;
            place = match steps[place] {
                From::Same => place,
                From::Previous => place - 1,
                From::Over => self.over(place).unwrap_or(place),
            };
        }
        places
    }

    /// The model's state for every frame, for training.
    #[must_use]
    pub fn states(&self) -> Vec<usize> {
        let places = self.places(true);
        places.into_iter().map(|place| self.state(place)).collect()
    }

    /// The sounds heard so far, without the silences.
    #[must_use]
    pub fn spans(&self, whole: bool) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        let mut before = usize::MAX;
        for (at, place) in self.places(whole).into_iter().enumerate() {
            let which = place / PARTS;
            let sound = self.sounds[which];
            if sound != SILENCE {
                match spans.last_mut() {
                    Some(span) if before == which => span.end = at + 1,
                    _ => spans.push(Span {
                        sound,
                        start: at,
                        end: at + 1,
                    }),
                }
            }
            before = which;
        }
        spans
    }
}
