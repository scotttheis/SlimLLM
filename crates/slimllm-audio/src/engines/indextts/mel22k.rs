//! The 22,050 Hz reference mel used by S2Mel and BigVGAN.

use candle_core::{Device, Tensor};
use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

use crate::error::AudioError;

const SAMPLE_RATE: usize = 22_050;
const FFT_SIZE: usize = 1024;
const HOP_SIZE: usize = 256;
const PADDING: usize = (FFT_SIZE - HOP_SIZE) / 2;
const MEL_BINS: usize = 80;
const SPECTRUM_BINS: usize = FFT_SIZE / 2 + 1;

/// Computes the IndexTTS S2Mel log-mel from mono 22,050 Hz samples `[N]` as `[1, 80, frames]`.
///
/// The STFT uses a periodic Hann window, 384-sample reflect padding, Slaney
/// mel filters and `log(max(mel, 1e-5))`.
pub(crate) fn mel_spectrogram(samples: &[f32]) -> Result<Tensor, AudioError> {
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(AudioError::Engine(
            "IndexTTS mel requires finite mono samples at 22,050 Hz".into(),
        ));
    }
    let padded = reflect_pad(samples)?;
    let frames = (padded.len() - FFT_SIZE) / HOP_SIZE + 1;
    let window: [f32; FFT_SIZE] = std::array::from_fn(|index| {
        0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / FFT_SIZE as f32).cos()
    });
    let filters = slaney_filters();
    let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
    let mut spectrum = vec![Complex::new(0.0_f32, 0.0); FFT_SIZE];
    let mut scratch = vec![Complex::new(0.0_f32, 0.0); fft.get_inplace_scratch_len()];
    let mut magnitudes = [0.0_f32; SPECTRUM_BINS];
    let mut features = vec![0.0_f32; MEL_BINS * frames];

    for frame in 0..frames {
        let start = frame * HOP_SIZE;
        for index in 0..FFT_SIZE {
            spectrum[index] = Complex::new(padded[start + index] * window[index], 0.0);
        }
        fft.process_with_scratch(&mut spectrum, &mut scratch);
        for (magnitude, value) in magnitudes.iter_mut().zip(&spectrum) {
            *magnitude = (value.re * value.re + value.im * value.im + 1e-9).sqrt();
        }
        for (mel_bin, filter) in filters.iter().enumerate() {
            let energy = filter
                .iter()
                .zip(magnitudes.iter())
                .map(|(weight, magnitude)| weight * magnitude)
                .sum::<f32>()
                .max(1e-5);
            features[mel_bin * frames + frame] = energy.ln();
        }
    }

    Tensor::from_vec(features, (1, MEL_BINS, frames), &Device::Cpu)
        .map_err(|error| AudioError::Engine(format!("IndexTTS mel tensor: {error}")))
}

fn reflect_pad(samples: &[f32]) -> Result<Vec<f32>, AudioError> {
    if samples.len() <= PADDING {
        return Err(AudioError::Engine(format!(
            "IndexTTS mel reflect padding of {PADDING} needs more than {PADDING} samples"
        )));
    }
    let mut padded = Vec::with_capacity(samples.len() + PADDING * 2);
    padded.extend(samples[1..=PADDING].iter().rev().copied());
    padded.extend_from_slice(samples);
    padded.extend(
        samples[samples.len() - PADDING - 1..samples.len() - 1]
            .iter()
            .rev()
            .copied(),
    );
    Ok(padded)
}

fn slaney_filters() -> Vec<Vec<f32>> {
    let max_mel = hz_to_mel(SAMPLE_RATE as f64 / 2.0);
    let edges: Vec<f64> = (0..MEL_BINS + 2)
        .map(|index| max_mel * index as f64 / (MEL_BINS + 1) as f64)
        .map(mel_to_hz)
        .collect();
    (0..MEL_BINS)
        .map(|band| {
            let lower_width = edges[band + 1] - edges[band];
            let upper_width = edges[band + 2] - edges[band + 1];
            let area_scale = 2.0 / (edges[band + 2] - edges[band]);
            (0..SPECTRUM_BINS)
                .map(|bin| {
                    let frequency = bin as f64 * SAMPLE_RATE as f64 / FFT_SIZE as f64;
                    let ascending = (frequency - edges[band]) / lower_width;
                    let descending = (edges[band + 2] - frequency) / upper_width;
                    let triangle = ascending.min(descending).max(0.0) as f32;
                    (f64::from(triangle) * area_scale) as f32
                })
                .collect()
        })
        .collect()
}

fn hz_to_mel(frequency: f64) -> f64 {
    if frequency < 1000.0 {
        frequency / (200.0 / 3.0)
    } else {
        15.0 + (frequency / 1000.0).ln() / log_step()
    }
}

fn mel_to_hz(mel: f64) -> f64 {
    if mel < 15.0 {
        mel * (200.0 / 3.0)
    } else {
        1000.0 * (log_step() * (mel - 15.0)).exp()
    }
}

fn log_step() -> f64 {
    6.4_f64.ln() / 27.0
}
