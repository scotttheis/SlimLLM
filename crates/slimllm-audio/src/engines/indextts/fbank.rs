//! Kaldi filterbank features shared by CAMPPlus and SeamlessM4T.

use candle_core::{DType, Device, Tensor};
use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

use crate::error::AudioError;

const SAMPLE_RATE: usize = 16_000;
const WINDOW_SIZE: usize = 400;
const WINDOW_SHIFT: usize = 160;
const FFT_SIZE: usize = 512;
const MEL_BINS: usize = 80;
const POWER_BINS: usize = FFT_SIZE / 2 + 1;
const PREEMPHASIS: f32 = 0.97;

/// SeamlessM4T input features `[1, frames / 2, 160]` and all-one mask `[1, frames / 2]`.
pub(crate) struct SeamlessFeatures {
    /// Pair-stacked, per-bin normalised features `[1, frames / 2, 160]`.
    pub(crate) input_features: Tensor,
    /// Valid-frame mask `[1, frames / 2]`; all positions are one for a single clip.
    pub(crate) attention_mask: Tensor,
}

/// Computes torchaudio Kaldi fbank features from mono 16 kHz audio `[N]` as `[T, 80]`.
pub(crate) fn kaldi_fbank(samples: &[f32]) -> Result<Tensor, AudioError> {
    let (features, frames) = fbank_values(samples, 1.0)?;
    Tensor::from_vec(features, (frames, MEL_BINS), &Device::Cpu)
        .map_err(|error| AudioError::Engine(format!("IndexTTS fbank tensor: {error}")))
}

/// Extracts SeamlessM4T features `[1, T/2, 160]` and its all-one mask `[1, T/2]`.
pub(crate) fn seamless_m4t_features(samples: &[f32]) -> Result<SeamlessFeatures, AudioError> {
    let (mut features, frames) = seamless_fbank_values(samples)?;
    if frames < 2 {
        return Err(AudioError::Engine(
            "SeamlessM4T needs at least two Kaldi fbank frames".into(),
        ));
    }

    for mel_bin in 0..MEL_BINS {
        let mean = (0..frames)
            .map(|frame| features[frame * MEL_BINS + mel_bin])
            .sum::<f32>()
            / frames as f32;
        let variance = (0..frames)
            .map(|frame| {
                let delta = features[frame * MEL_BINS + mel_bin] - mean;
                delta * delta
            })
            .sum::<f32>()
            / (frames - 1) as f32;
        let scale = (variance + 1e-7).sqrt();
        for frame in 0..frames {
            features[frame * MEL_BINS + mel_bin] =
                (features[frame * MEL_BINS + mel_bin] - mean) / scale;
        }
    }

    let stacked_frames = frames / 2;
    let stacked_len = stacked_frames * MEL_BINS * 2;
    let input_features = Tensor::from_vec(
        features.into_iter().take(stacked_len).collect(),
        (1, stacked_frames, MEL_BINS * 2),
        &Device::Cpu,
    )
    .map_err(|error| AudioError::Engine(format!("IndexTTS Seamless features: {error}")))?;
    let attention_mask = Tensor::ones((1, stacked_frames), DType::F32, &Device::Cpu)
        .map_err(|error| AudioError::Engine(format!("IndexTTS Seamless mask: {error}")))?;
    Ok(SeamlessFeatures {
        input_features,
        attention_mask,
    })
}

fn seamless_fbank_values(samples: &[f32]) -> Result<(Vec<f32>, usize), AudioError> {
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(AudioError::Engine(
            "IndexTTS fbank requires finite mono samples at 16 kHz".into(),
        ));
    }
    if samples.len() < WINDOW_SIZE {
        return Err(AudioError::Engine(format!(
            "IndexTTS fbank needs at least {WINDOW_SIZE} samples at 16 kHz"
        )));
    }

    let frames = 1 + (samples.len() - WINDOW_SIZE) / WINDOW_SHIFT;
    let window = seamless_povey_window();
    let filters = seamless_mel_filters();
    let fft = FftPlanner::<f64>::new().plan_fft_forward(FFT_SIZE);
    let mut signal = vec![Complex::new(0.0_f64, 0.0); FFT_SIZE];
    let mut scratch = vec![Complex::new(0.0_f64, 0.0); fft.get_inplace_scratch_len()];
    let mut features = Vec::with_capacity(frames * MEL_BINS);

    for frame_index in 0..frames {
        let start = frame_index * WINDOW_SHIFT;
        let mut dc = 0.0_f64;
        for sample in &samples[start..start + WINDOW_SIZE] {
            dc += f64::from(*sample * 32_768.0_f32);
        }
        dc /= WINDOW_SIZE as f64;

        let mut previous = 0.0_f64;
        for index in 0..WINDOW_SIZE {
            let centered = f64::from(samples[start + index] * 32_768.0_f32) - dc;
            let preemphasized =
                centered - f64::from(PREEMPHASIS) * if index == 0 { centered } else { previous };
            previous = centered;
            signal[index] = Complex::new(preemphasized * window[index], 0.0);
        }
        signal[WINDOW_SIZE..].fill(Complex::new(0.0_f64, 0.0));
        fft.process_with_scratch(&mut signal, &mut scratch);

        for filter in &filters {
            let energy = filter
                .iter()
                .zip(&signal[..POWER_BINS])
                .map(|(weight, value)| {
                    let real = f64::from(value.re as f32);
                    let imaginary = f64::from(value.im as f32);
                    let magnitude = real.hypot(imaginary);
                    weight * magnitude * magnitude
                })
                .sum::<f64>()
                .max(f64::from(f32::EPSILON));
            features.push(energy.ln() as f32);
        }
    }
    Ok((features, frames))
}

fn fbank_values(samples: &[f32], scale: f32) -> Result<(Vec<f32>, usize), AudioError> {
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(AudioError::Engine(
            "IndexTTS fbank requires finite mono samples at 16 kHz".into(),
        ));
    }
    if samples.len() < WINDOW_SIZE {
        return Err(AudioError::Engine(format!(
            "IndexTTS fbank needs at least {WINDOW_SIZE} samples at 16 kHz"
        )));
    }
    let frames = 1 + (samples.len() - WINDOW_SIZE) / WINDOW_SHIFT;
    let window = povey_window();
    let filters = kaldi_mel_filters();
    let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
    let mut signal = vec![Complex::new(0.0_f32, 0.0); FFT_SIZE];
    let mut scratch = vec![Complex::new(0.0_f32, 0.0); fft.get_inplace_scratch_len()];
    let mut power = [0.0_f32; POWER_BINS];
    let mut features = Vec::with_capacity(frames * MEL_BINS);

    for frame_index in 0..frames {
        let start = frame_index * WINDOW_SHIFT;
        let mut dc = 0.0_f32;
        for sample in &samples[start..start + WINDOW_SIZE] {
            dc += *sample * scale;
        }
        dc /= WINDOW_SIZE as f32;

        let mut previous = 0.0_f32;
        for index in 0..WINDOW_SIZE {
            let centered = samples[start + index] * scale - dc;
            let preemphasized =
                centered - PREEMPHASIS * if index == 0 { centered } else { previous };
            previous = centered;
            signal[index] = Complex::new(preemphasized * window[index], 0.0);
        }
        signal[WINDOW_SIZE..].fill(Complex::new(0.0_f32, 0.0));
        fft.process_with_scratch(&mut signal, &mut scratch);

        for (bin, spectrum) in power.iter_mut().zip(&signal) {
            *bin = spectrum.re * spectrum.re + spectrum.im * spectrum.im;
        }
        for filter in &filters {
            let energy = filter
                .iter()
                .zip(power.iter())
                .map(|(weight, value)| weight * value)
                .sum::<f32>()
                .max(f32::EPSILON);
            features.push(energy.ln());
        }
    }
    Ok((features, frames))
}

fn povey_window() -> [f32; WINDOW_SIZE] {
    std::array::from_fn(|index| {
        let phase = std::f32::consts::TAU * index as f32 / (WINDOW_SIZE - 1) as f32;
        (0.5 - 0.5 * phase.cos()).powf(0.85)
    })
}

fn seamless_povey_window() -> [f64; WINDOW_SIZE] {
    std::array::from_fn(|index| {
        let phase = std::f64::consts::TAU * index as f64 / (WINDOW_SIZE - 1) as f64;
        (0.5 - 0.5 * phase.cos()).powf(0.85)
    })
}

fn kaldi_mel_filters() -> Vec<Vec<f32>> {
    let nyquist = SAMPLE_RATE as f64 / 2.0;
    let mel = |frequency: f64| 1127.0 * (1.0 + frequency / 700.0).ln();
    let lower_mel = mel(20.0);
    let upper_mel = mel(nyquist);
    let delta = (upper_mel - lower_mel) / (MEL_BINS + 1) as f64;

    (0..MEL_BINS)
        .map(|band| {
            let left = lower_mel + band as f64 * delta;
            let center = left + delta;
            let right = center + delta;
            (0..POWER_BINS)
                .map(|bin| {
                    if bin == POWER_BINS - 1 {
                        return 0.0;
                    }
                    let frequency = bin as f64 * SAMPLE_RATE as f64 / FFT_SIZE as f64;
                    let mel_frequency = mel(frequency);
                    let ascending = (mel_frequency - left) / (center - left);
                    let descending = (right - mel_frequency) / (right - center);
                    ascending.min(descending).max(0.0) as f32
                })
                .collect()
        })
        .collect()
}

fn seamless_mel_filters() -> Vec<Vec<f64>> {
    let mel = |frequency: f64| 1127.0 * (1.0 + frequency / 700.0).ln();
    let lower_mel = mel(20.0);
    let upper_mel = mel((SAMPLE_RATE / 2) as f64);
    let delta = (upper_mel - lower_mel) / (MEL_BINS + 1) as f64;

    (0..MEL_BINS)
        .map(|band| {
            let left = lower_mel + band as f64 * delta;
            let center = left + delta;
            let right = center + delta;
            (0..POWER_BINS)
                .map(|bin| {
                    let frequency = bin as f64 * SAMPLE_RATE as f64 / FFT_SIZE as f64;
                    let mel_frequency = mel(frequency);
                    let ascending = (mel_frequency - left) / (center - left);
                    let descending = (right - mel_frequency) / (right - center);
                    ascending.min(descending).max(0.0)
                })
                .collect()
        })
        .collect()
}
