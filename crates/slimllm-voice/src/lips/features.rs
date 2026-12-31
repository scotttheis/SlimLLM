//! What speech sounds like, a hundred times a second: the usual 13 numbers for the shape of
//! the voice (MFCC), how fast they change, and how fast that changes.

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// Numbers for the shape of the voice.
pub const SHAPE: usize = 13;
/// Those, their change, and the change of that.
pub const WIDTH: usize = SHAPE * 3;
pub type Frame = [f32; WIDTH];

const BANDS: usize = 26;
const LOWEST: f32 = 60.0;
const HIGHEST: f32 = 7600.0;
/// Frames of sound needed after a moment to know how it changes.
const AHEAD: usize = 4;

pub struct Features {
    rate: f32,
    step: usize,
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    /// For each band: its first bin and the weights from there.
    bands: Vec<(usize, Vec<f32>)>,
    /// Sound not used up yet.
    held: Vec<f32>,
    before: f32,
    shapes: Vec<[f32; SHAPE]>,
    given: usize,
}

fn mel(hertz: f32) -> f32 {
    2595.0 * (1.0 + hertz / 700.0).log10()
}

fn hertz(mel: f32) -> f32 {
    700.0 * (10f32.powf(mel / 2595.0) - 1.0)
}

fn bands(rate: f32, size: usize) -> Vec<(usize, Vec<f32>)> {
    let part = (mel(HIGHEST) - mel(LOWEST)) / (BANDS + 1) as f32;
    let edge = |i: usize| hertz(mel(LOWEST) + part * i as f32);
    (0..BANDS)
        .map(|band| {
            let (low, middle, high) = (edge(band), edge(band + 1), edge(band + 2));
            let weights = (0..=size / 2).map(|bin| {
                let f = bin as f32 * rate / size as f32;
                let up = (f - low) / (middle - low);
                up.min((high - f) / (high - middle)).max(0.0)
            });
            let weights: Vec<f32> = weights.collect();
            let first = weights.iter().position(|w| *w > 0.0).unwrap_or(0);
            let last = weights.iter().rposition(|w| *w > 0.0).unwrap_or(0);
            (first, weights[first..=last].to_vec())
        })
        .collect()
}

impl Features {
    #[must_use]
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(8000) as f32;
        let length = (rate * 0.025) as usize;
        let size = length.next_power_of_two();
        let turn = std::f32::consts::TAU / (length - 1) as f32;
        Self {
            rate,
            step: (rate * 0.01) as usize,
            window: (0..length)
                .map(|i| 0.54 - 0.46 * (turn * i as f32).cos())
                .collect(),
            fft: FftPlanner::new().plan_fft_forward(size),
            bands: bands(rate, size),
            // So that a frame is in the middle of its window.
            held: vec![0.0; length / 2],
            before: 0.0,
            shapes: Vec::new(),
            given: 0,
        }
    }

    /// Seconds from one frame to the next.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        self.step as f32 / self.rate
    }

    /// More sound; returns the frames that are now complete.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Frame> {
        self.hear(samples);
        self.give(self.shapes.len().saturating_sub(AHEAD))
    }

    /// No more sound: the last frames.
    pub fn finish(&mut self) -> Vec<Frame> {
        let quiet = vec![0.0; self.window.len() / 2];
        self.hear(&quiet);
        self.give(self.shapes.len())
    }

    fn hear(&mut self, samples: &[f32]) {
        for sample in samples {
            self.held.push(sample - 0.97 * self.before);
            self.before = *sample;
        }
        let mut at = 0;
        while at + self.window.len() <= self.held.len() {
            let shape = self.shape(&self.held[at..at + self.window.len()]);
            self.shapes.push(shape);
            at += self.step;
        }
        self.held.drain(..at.min(self.held.len()));
    }

    fn shape(&self, sound: &[f32]) -> [f32; SHAPE] {
        let mut bins: Vec<Complex<f32>> = sound
            .iter()
            .zip(&self.window)
            .map(|(sample, weight)| Complex::new(sample * weight, 0.0))
            .collect();
        bins.resize(self.fft.len(), Complex::default());
        self.fft.process(&mut bins);
        let mut loud = [0.0f32; BANDS];
        for (loud, (first, weights)) in loud.iter_mut().zip(&self.bands) {
            let bins = bins[*first..].iter().zip(weights);
            let sum: f32 = bins.map(|(bin, weight)| bin.norm_sqr() * weight).sum();
            *loud = (sum + 1e-6).ln();
        }
        let scale = (2.0 / BANDS as f32).sqrt();
        std::array::from_fn(|k| {
            let turn = std::f32::consts::PI * k as f32 / BANDS as f32;
            let parts = loud.iter().enumerate();
            scale
                * parts
                    .map(|(i, l)| l * (turn * (i as f32 + 0.5)).cos())
                    .sum::<f32>()
        })
    }

    fn give(&mut self, until: usize) -> Vec<Frame> {
        let frames = (self.given..until).map(|at| self.frame(at)).collect();
        self.given = self.given.max(until);
        frames
    }

    fn frame(&self, at: usize) -> Frame {
        let last = self.shapes.len() as isize - 1;
        let shape = |by: isize, k: usize| {
            let i = (at as isize + by).clamp(0, last);
            self.shapes[i as usize][k]
        };
        let change = |by: isize, k: usize| {
            0.2 * (shape(by + 2, k) - shape(by - 2, k))
                + 0.1 * (shape(by + 1, k) - shape(by - 1, k))
        };
        std::array::from_fn(|i| {
            let k = i % SHAPE;
            match i / SHAPE {
                0 => shape(0, k),
                1 => change(0, k),
                _ => 0.2 * (change(2, k) - change(-2, k)) + 0.1 * (change(1, k) - change(-1, k)),
            }
        })
    }
}

/// What a voice is like on average: its shape, and its quietest and loudest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typical {
    pub shape: [f32; SHAPE],
    pub quiet: f32,
    pub loud: f32,
}

/// Takes out what differs between voices and microphones, learning as it goes.
#[derive(Clone, Debug)]
pub struct Level {
    now: Typical,
    heard: f32,
}

/// The average starts out as sure as after this many frames of speech.
const SURE: f32 = 100.0;
/// And goes on learning at least this fast.
const SUREST: f32 = 1500.0;
/// The quietest and loudest are forgotten this slowly.
const FORGET: f32 = 0.002;
/// Louder than this part of the way from quiet to loud is speech.
const SPEECH: f32 = 0.35;

impl Level {
    #[must_use]
    pub fn new(typical: &Typical) -> Self {
        Self {
            now: typical.clone(),
            heard: SURE,
        }
    }

    #[must_use]
    pub fn typical(&self) -> &Typical {
        &self.now
    }

    /// Evens `frame` out; returns how loud it is, from 0 to 1.
    pub fn settle(&mut self, frame: &mut Frame) -> f32 {
        let (now, volume) = (&mut self.now, frame[0]);
        let toward = |from: f32, all: bool| from + (volume - from) * if all { 1.0 } else { FORGET };
        now.loud = toward(now.loud, volume > now.loud);
        now.quiet = toward(now.quiet, volume < now.quiet);
        let loud = (volume - now.quiet) / (now.loud - now.quiet).max(1.0);
        if loud > SPEECH {
            self.heard = (self.heard + 1.0).min(SUREST);
            for (mean, value) in now.shape.iter_mut().zip(frame.iter()) {
                *mean += (value - *mean) / self.heard;
            }
        }
        for (value, mean) in frame.iter_mut().zip(&now.shape) {
            *value -= mean;
        }
        loud.clamp(0.0, 1.0)
    }
}
