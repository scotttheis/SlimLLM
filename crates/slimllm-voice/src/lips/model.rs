//! What each sound sounds like. Made by `examples/train_lips.rs` from speech of our own
//! stock voices; nothing in it comes from anyone else's recordings.

use super::SOUNDS;
use super::features::{Frame, SHAPE, Typical, WIDTH};
use crate::error::{Result, VoiceError};

/// Every sound has a beginning, a middle and an end.
pub const PARTS: usize = 3;
pub const STATES: usize = SOUNDS.len() * PARTS;
/// Ways each of those can sound.
pub const MIXES: usize = 4;
const MAGIC: &[u8; 4] = b"SLP1";

/// One way a part of a sound can sound: a bell curve for each number.
#[derive(Clone, Debug, PartialEq)]
pub struct Bell {
    pub share: f32,
    pub mean: Frame,
    pub spread: Frame,
}

impl Bell {
    /// The part of the likelihood that does not depend on the frame.
    fn base(&self) -> f32 {
        self.share.ln() - 0.5 * self.spread.iter().map(|v| v.ln()).sum::<f32>()
    }

    fn far(&self, frame: &Frame) -> f32 {
        let parts = frame.iter().zip(&self.mean).zip(&self.spread);
        parts.map(|((x, m), v)| (x - m) * (x - m) / v).sum()
    }
}

pub struct Model {
    pub typical: Typical,
    /// `STATES` lists of bells, each with its [`Bell::base`].
    states: Vec<Vec<(f32, Bell)>>,
}

impl Model {
    #[must_use]
    pub fn new(typical: Typical, states: Vec<Vec<Bell>>) -> Self {
        let known = |bells: Vec<Bell>| bells.into_iter().map(|b| (b.base(), b)).collect();
        Self {
            typical,
            states: states.into_iter().map(known).collect(),
        }
    }

    pub fn built_in() -> Result<Self> {
        Self::read(include_bytes!("../../assets/lips/sounds.bin"))
            .ok_or_else(|| VoiceError::Model("the built-in lip model is damaged".into()))
    }

    /// The likelihood of `frame` in each bell of `state`, as logarithms.
    pub fn each<'a>(&'a self, state: usize, frame: &'a Frame) -> impl Iterator<Item = f32> + 'a {
        let bells = self.states[state].iter();
        bells.map(|(base, bell)| base - 0.5 * bell.far(frame))
    }

    /// How well `frame` fits `state`; a logarithm, higher is better.
    #[must_use]
    pub fn fit(&self, state: usize, frame: &Frame) -> f32 {
        let best = self.each(state, frame).fold(f32::NEG_INFINITY, f32::max);
        best + self
            .each(state, frame)
            .map(|one| (one - best).exp())
            .sum::<f32>()
            .ln()
    }

    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let mut put = |numbers: &[f32]| {
            out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        };
        put(&self.typical.shape);
        put(&[self.typical.quiet, self.typical.loud]);
        for (_, bell) in self.states.iter().flatten() {
            put(&[bell.share]);
            put(&bell.mean);
            put(&bell.spread);
        }
        out
    }

    #[must_use]
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let numbers: Vec<f32> = bytes
            .strip_prefix(MAGIC)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let (typical, bells) = numbers.split_at_checked(SHAPE + 2)?;
        let whole = bells.len() == STATES * MIXES * (1 + 2 * WIDTH);
        if !whole || numbers.iter().any(|n| !n.is_finite()) {
            return None;
        }
        let bells: Option<Vec<Bell>> = bells
            .as_chunks::<{ 1 + 2 * WIDTH }>()
            .0
            .iter()
            .map(|one| {
                Some(Bell {
                    share: one[0],
                    mean: one[1..=WIDTH].try_into().ok()?,
                    spread: one[1 + WIDTH..].try_into().ok()?,
                })
            })
            .collect();
        let typical = Typical {
            shape: typical[..SHAPE].try_into().ok()?,
            quiet: typical[SHAPE],
            loud: typical[SHAPE + 1],
        };
        let states = bells?
            .as_chunks::<MIXES>()
            .0
            .iter()
            .map(|one| one.to_vec())
            .collect();
        Some(Self::new(typical, states))
    }
}
