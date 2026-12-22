//! Mono sample-rate conversion for a live stream: feed any amount of audio as it arrives and
//! take back whatever converted audio is ready (the whole-clip `resample_mono` cannot do this).

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Async, FixedAsync, Resampler, SincInterpolationParameters, WindowFunction};

use crate::SoundError;

const CHUNK_FRAMES: usize = 512;

pub struct StreamResampler {
    /// `None` when both rates are equal.
    inner: Option<Async<f32>>,
    pending: Vec<f32>,
    out: Vec<f32>,
}

fn resample_error(error: impl std::fmt::Display) -> SoundError {
    SoundError::Resample(error.to_string())
}

impl StreamResampler {
    pub fn new(from: u32, to: u32) -> Result<Self, SoundError> {
        if from == 0 || to == 0 {
            return Err(SoundError::InvalidInput(
                "sample rates must be greater than zero".into(),
            ));
        }
        let inner = if from == to {
            None
        } else {
            let parameters = SincInterpolationParameters::new(64, WindowFunction::BlackmanHarris2);
            let ratio = f64::from(to) / f64::from(from);
            Some(
                Async::<f32>::new_sinc(ratio, 1.0, &parameters, CHUNK_FRAMES, 1, FixedAsync::Input)
                    .map_err(resample_error)?,
            )
        };
        let out = vec![
            0.0;
            inner
                .as_ref()
                .map_or(0, rubato::Resampler::output_frames_max)
        ];
        Ok(Self {
            inner,
            pending: Vec::new(),
            out,
        })
    }

    /// Adds input samples and returns all the output that can be produced so far.
    pub fn process(&mut self, input: &[f32]) -> Result<Vec<f32>, SoundError> {
        let Some(resampler) = self.inner.as_mut() else {
            return Ok(input.to_vec());
        };
        self.pending.extend_from_slice(input);
        let mut produced = Vec::new();
        loop {
            let needed = resampler.input_frames_next();
            if self.pending.len() < needed {
                break;
            }
            let adapter_in = InterleavedSlice::new(&self.pending[..needed], 1, needed)
                .map_err(resample_error)?;
            let capacity = self.out.len();
            let mut adapter_out =
                InterleavedSlice::new_mut(&mut self.out, 1, capacity).map_err(resample_error)?;
            let (used, made) = resampler
                .process_into_buffer(&adapter_in, &mut adapter_out, None)
                .map_err(resample_error)?;
            produced.extend_from_slice(&self.out[..made]);
            self.pending.drain(..used);
        }
        Ok(produced)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, seconds: f32, hz: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize)
            .map(|n| (2.0 * std::f32::consts::PI * hz * n as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    fn zero_crossings(samples: &[f32]) -> usize {
        samples
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count()
    }

    #[test]
    fn output_length_follows_the_ratio_and_the_tone_keeps_its_pitch() {
        for from in [48_000u32, 44_100, 8_000] {
            let input = tone(from, 2.0, 440.0);
            let mut resampler = StreamResampler::new(from, 16_000).unwrap();
            let mut out = Vec::new();
            // Uneven pieces, like real audio callbacks.
            for piece in input.chunks(441) {
                out.extend(resampler.process(piece).unwrap());
            }
            let expected = 32_000i64;
            assert!(
                (out.len() as i64 - expected).abs() < 1100,
                "{from}: {} samples",
                out.len()
            );
            // Skip the start-up delay, then count whole cycles: 440 Hz over 1.5 s.
            let body = &out[8_000..];
            let seconds = body.len() as f32 / 16_000.0;
            let hz = zero_crossings(body) as f32 / seconds;
            assert!((hz - 440.0).abs() < 8.0, "{from}: {hz} Hz");
        }
    }

    #[test]
    fn equal_rates_pass_through_and_zero_is_refused() {
        let mut same = StreamResampler::new(16_000, 16_000).unwrap();
        assert_eq!(same.process(&[0.1, 0.2]).unwrap(), vec![0.1, 0.2]);
        assert!(StreamResampler::new(0, 16_000).is_err());
    }
}
