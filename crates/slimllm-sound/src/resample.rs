//! Mono sample-rate conversion using Rubato's delay-compensated whole-clip API.

use rubato::audioadapter_buffers::owned::InterleavedOwned;
use rubato::{Async, FixedAsync, Resampler, SincInterpolationParameters, WindowFunction};

use crate::SoundError;

/// Resamples mono audio to `to` samples per second.
pub fn resample_mono(samples: &[f32], from: u32, to: u32) -> Result<Vec<f32>, SoundError> {
    if from == 0 || to == 0 {
        return Err(SoundError::InvalidInput(
            "sample rates must be greater than zero".into(),
        ));
    }
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(SoundError::InvalidInput(
            "samples must be finite numbers".into(),
        ));
    }
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    if from == to {
        return Ok(samples.to_vec());
    }

    let input = InterleavedOwned::new_from(samples.to_vec(), 1, samples.len())
        .map_err(|error| SoundError::Resample(error.to_string()))?;
    let parameters = SincInterpolationParameters::new(128, WindowFunction::BlackmanHarris2);
    let ratio = f64::from(to) / f64::from(from);
    let mut resampler = Async::<f32>::new_sinc(ratio, 1.0, &parameters, 1024, 1, FixedAsync::Input)
        .map_err(|error| SoundError::Resample(error.to_string()))?;
    let output = resampler
        .process_all(&input, samples.len(), None)
        .map_err(|error| SoundError::Resample(error.to_string()))?;
    Ok(output.take_data())
}
