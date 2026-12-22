//! Official Qwen3-TTS speaker mel features.

use candle_core::{Device, Tensor};
use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

use crate::error::AudioError;

const SAMPLE_RATE: usize = 24_000;
const FFT_SIZE: usize = 1024;
const HOP: usize = 256;
const PADDING: usize = (FFT_SIZE - HOP) / 2;
const MEL_BANDS: usize = 128;
const SPECTRUM_BINS: usize = FFT_SIZE / 2 + 1;

/// Converts mono 24 kHz samples `[N]` to CPU F32 log-mel features `[1, frames, 128]`.
///
/// Uses the official periodic Hann STFT and Slaney mel filters. Requires more than
/// 384 finite samples; partial trailing frames are dropped (`frames = N / 256`).
pub fn speaker_mel(samples: &[f32]) -> Result<Tensor, AudioError> {
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(AudioError::Engine(
            "speaker mel requires finite mono samples at 24 kHz".into(),
        ));
    }
    let padded = reflect_pad(samples, PADDING)?;
    let frames = (padded.len() - FFT_SIZE) / HOP + 1;
    let window: Vec<f32> = (0..FFT_SIZE)
        .map(|index| 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / FFT_SIZE as f32).cos())
        .collect();
    let filters = slaney_filters();
    let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
    let mut buffer = vec![Complex::new(0.0, 0.0); FFT_SIZE];
    let mut scratch = vec![Complex::new(0.0, 0.0); fft.get_inplace_scratch_len()];
    let mut magnitude = [0.0_f32; SPECTRUM_BINS];
    let mut features = Vec::with_capacity(frames * MEL_BANDS);

    for frame in 0..frames {
        for (index, value) in buffer.iter_mut().enumerate() {
            *value = Complex::new(padded[frame * HOP + index] * window[index], 0.0);
        }
        fft.process_with_scratch(&mut buffer, &mut scratch);
        for (value, spectrum) in magnitude.iter_mut().zip(&buffer) {
            *value = (spectrum.re * spectrum.re + spectrum.im * spectrum.im + 1e-9).sqrt();
        }
        for filter in &filters {
            let energy: f32 = filter
                .iter()
                .map(|&(bin, weight)| magnitude[bin] * weight)
                .sum();
            features.push(energy.max(1e-5).ln());
        }
    }
    Tensor::from_vec(features, (1, frames, MEL_BANDS), &Device::Cpu)
        .map_err(|error| AudioError::Engine(format!("speaker mel: {error}")))
}

fn reflect_pad(samples: &[f32], padding: usize) -> Result<Vec<f32>, AudioError> {
    if padding >= samples.len() {
        return Err(AudioError::Engine(format!(
            "speaker mel reflect padding of {padding} needs more than {padding} samples"
        )));
    }
    let mut padded = Vec::with_capacity(samples.len() + 2 * padding);
    padded.extend(samples[1..padding + 1].iter().rev().copied());
    padded.extend_from_slice(samples);
    padded.extend(
        samples[samples.len() - padding - 1..samples.len() - 1]
            .iter()
            .rev()
            .copied(),
    );
    Ok(padded)
}

fn slaney_filters() -> Vec<Vec<(usize, f32)>> {
    // Librosa uses a linear scale below 1 kHz, then a logarithmic scale with
    // 27 mel steps between 1 kHz and 6.4 kHz (htk=False).
    let log_step = 6.4_f64.ln() / 27.0;
    let max_mel = 15.0 + (SAMPLE_RATE as f64 / 2.0 / 1000.0).ln() / log_step;
    let edges: Vec<f64> = (0..MEL_BANDS + 2)
        .map(|index| {
            let mel = max_mel * index as f64 / (MEL_BANDS + 1) as f64;
            if mel < 15.0 {
                mel * (200.0 / 3.0)
            } else {
                1000.0 * (log_step * (mel - 15.0)).exp()
            }
        })
        .collect();
    (0..MEL_BANDS)
        .map(|band| {
            let lower_width = edges[band + 1] - edges[band];
            let upper_width = edges[band + 2] - edges[band + 1];
            let normalization = 2.0 / (edges[band + 2] - edges[band]);
            (0..SPECTRUM_BINS)
                .filter_map(|bin| {
                    let hz = bin as f64 * SAMPLE_RATE as f64 / FFT_SIZE as f64;
                    let lower = (hz - edges[band]) / lower_width;
                    let upper = (edges[band + 2] - hz) / upper_width;
                    // Librosa stores triangles in F32 before applying F64 area
                    // normalization. Keep only nonzero bins for the mel product.
                    let triangle = lower.min(upper).max(0.0) as f32;
                    (triangle > 0.0).then_some((bin, (f64::from(triangle) * normalization) as f32))
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
#[path = "mel_tests.rs"]
mod tests;
