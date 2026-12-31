//! Which sound is being spoken when, so that a mouth can follow the words
//! (docs/LIP_SYNC.md). The words are known, because we speak them ourselves: a word list
//! turns them into sounds, and a small model of our own finds where each one is in the
//! speech, while it is being made.

pub mod align;
pub mod features;
pub mod model;
pub mod numbers;
pub mod spelling;
pub mod track;
pub mod words;

use align::Aligner;
use features::{Features, Level};
use model::Model;
use words::Words;

/// The sounds of English as the CMU word list writes them, and silence last.
pub const SOUNDS: [&str; 40] = [
    "AA", "AE", "AH", "AO", "AW", "AY", "B", "CH", "D", "DH", "EH", "ER", "EY", "F", "G", "HH",
    "IH", "IY", "JH", "K", "L", "M", "N", "NG", "OW", "OY", "P", "R", "S", "SH", "T", "TH", "UH",
    "UW", "V", "W", "Y", "Z", "ZH", "SIL",
];
/// Silence in [`SOUNDS`].
pub const SILENCE: u8 = 39;

/// The place of a sound in [`SOUNDS`].
#[must_use]
pub fn sound(name: &str) -> Option<u8> {
    let at = SOUNDS.iter().position(|known| *known == name)?;
    u8::try_from(at).ok()
}

/// One sound of the speech. Times are in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    /// One of [`SOUNDS`], never silence.
    pub sound: &'static str,
    pub start: f32,
    pub end: f32,
    /// From 0 (whispered) to 1 (the loudest of this voice).
    pub loud: f32,
}

/// Follows one sentence after another.
pub struct LipReader {
    words: Words,
    model: Model,
    /// How the voice sounds in general, learned as it speaks.
    level: Level,
    now: Option<Sentence>,
}

struct Sentence {
    features: Features,
    aligner: Aligner,
    /// How loud each moment is.
    loud: Vec<f32>,
}

impl LipReader {
    /// Unpacks the built-in word list and model: some milliseconds.
    pub fn new() -> crate::Result<Self> {
        let model = Model::built_in()?;
        Ok(Self {
            words: Words::built_in()?,
            level: Level::new(&model.typical),
            model,
            now: None,
        })
    }

    /// Another voice speaks from here on.
    pub fn new_voice(&mut self) {
        self.level = Level::new(&self.model.typical);
    }

    /// A new sentence starts, `rate` samples a second.
    pub fn begin(&mut self, text: &str, rate: u32) {
        self.begin_sounds(&self.words.sounds(text), rate);
    }

    /// Like [`Self::begin`], from the sounds of each word.
    pub fn begin_sounds(&mut self, words: &[Vec<u8>], rate: u32) {
        self.now = Some(Sentence {
            features: Features::new(rate),
            aligner: Aligner::new(words),
            loud: Vec::new(),
        });
    }

    /// More speech. Returns every sound of the sentence so far, timed from its start; the
    /// newest ones may still move a little.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Cue> {
        self.follow(Some(samples))
    }

    /// The sentence is complete.
    pub fn finish(&mut self) -> Vec<Cue> {
        let cues = self.follow(None);
        self.now = None;
        cues
    }

    fn follow(&mut self, samples: Option<&[f32]>) -> Vec<Cue> {
        let Some(now) = self.now.as_mut() else {
            return Vec::new();
        };
        let fresh = match samples {
            Some(samples) => now.features.push(samples),
            None => now.features.finish(),
        };
        for mut frame in fresh {
            now.loud.push(self.level.settle(&mut frame));
            now.aligner.push(&self.model, &frame);
        }
        let step = now.features.seconds();
        let spans = now.aligner.spans(samples.is_none());
        spans
            .into_iter()
            .map(|span| {
                let part = &now.loud[span.start..span.end];
                Cue {
                    sound: SOUNDS[usize::from(span.sound)],
                    start: span.start as f32 * step,
                    end: span.end as f32 * step,
                    loud: part.iter().sum::<f32>() / part.len() as f32,
                }
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "lips_tests.rs"]
mod tests;
