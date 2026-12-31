//! The sounds handed to the loudspeaker, and which of them is heard right now.

use std::collections::VecDeque;
use std::time::Duration;

use super::Cue;

/// How far around now is told: enough for a mouth to get ready and to relax again.
const BEFORE: f64 = 0.5;
const AFTER: f64 = 0.8;

/// Times are seconds of sound since the track began.
#[derive(Debug, Default)]
pub struct Track {
    /// Sound handed over so far.
    given: f64,
    /// Where the newest sentence starts.
    sentence: f64,
    done: VecDeque<(f64, Cue)>,
    newest: Vec<Cue>,
}

impl Track {
    /// A new sentence starts with the next sound.
    pub fn begin(&mut self) {
        let start = self.sentence;
        self.done.extend(self.newest.drain(..).map(|c| (start, c)));
        self.sentence = self.given;
    }

    pub fn gave(&mut self, samples: usize, rate: u32) {
        self.given += samples as f64 / f64::from(rate.max(1));
    }

    /// All the sounds of the newest sentence, timed from its start.
    pub fn set(&mut self, cues: Vec<Cue>) {
        self.newest = cues;
    }

    /// Nothing that was handed over will be heard any more.
    pub fn clear(&mut self) {
        self.done.clear();
        self.newest.clear();
    }

    /// The sounds around now, timed from now (what was heard already is below zero).
    /// `queued`: sound handed over and not heard yet.
    pub fn around(&mut self, queued: Duration) -> Vec<Cue> {
        let now = self.given - queued.as_secs_f64();
        let past = |start: f64, cue: &Cue| start + f64::from(cue.end) < now - BEFORE;
        while self.done.front().is_some_and(|(s, cue)| past(*s, cue)) {
            self.done.pop_front();
        }
        let newest = self.newest.iter().map(|cue| (self.sentence, *cue));
        self.done
            .iter()
            .copied()
            .chain(newest)
            .filter(|(start, cue)| !past(*start, cue) && start + f64::from(cue.start) < now + AFTER)
            .map(|(start, cue)| {
                let shift = (start - now) as f32;
                Cue {
                    start: cue.start + shift,
                    end: cue.end + shift,
                    ..cue
                }
            })
            .collect()
    }
}
