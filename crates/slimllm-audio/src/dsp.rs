//! Duration-preserving audio post-processing.

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

use crate::worker::{NarratorSnapshot, PostProcess};

/// Audio below this level is treated as silence when trimming.
pub const SILENCE_THRESHOLD_DBFS: f32 = -50.0;

const KEEP_SILENCE_MS: u64 = 50;
const TARGET_PEAK: f32 = 0.891_250_9;
const MIN_SPEED: f32 = 0.5;
const MAX_SPEED: f32 = 2.0;
const PARAMETER_EPSILON: f32 = 0.000_1;
const MIN_PHASE_VOCODER_INPUT: usize = 128;
const MAX_FFT_SIZE: usize = 2_048;

/// Worker post-processing: pitch, playback speed, silence trim, then peak normalization.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dsp;

impl PostProcess for Dsp {
    fn process(
        &self,
        mut samples: Vec<f32>,
        sample_rate: u32,
        narrator: &NarratorSnapshot,
    ) -> Vec<f32> {
        if narrator.pitch_semitones.is_finite()
            && narrator.pitch_semitones.abs() > PARAMETER_EPSILON
        {
            samples = pitch_shift(&samples, sample_rate, narrator.pitch_semitones);
        }
        if narrator.speed.is_finite() && (narrator.speed - 1.0).abs() > PARAMETER_EPSILON {
            samples = time_stretch(&samples, sample_rate, narrator.speed);
        }
        let samples = trim_silence(&samples, sample_rate);
        peak_normalize(&samples)
    }
}

/// Changes playback speed while keeping pitch. `speed` is clamped to 0.5–2.0;
/// a speed of 0.8 returns about 1.25 times as many samples.
#[must_use]
pub fn time_stretch(samples: &[f32], sample_rate: u32, speed: f32) -> Vec<f32> {
    if samples.is_empty() || !speed.is_finite() {
        return samples.to_vec();
    }
    if (speed - 1.0).abs() <= PARAMETER_EPSILON {
        return samples.to_vec();
    }

    let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
    let Some(output_len) = scaled_length(samples.len(), speed.recip()) else {
        return samples.to_vec();
    };
    phase_vocoder_stretch(samples, output_len, sample_rate)
}

/// Shifts pitch by semitones and returns audio at its original duration.
#[must_use]
pub fn pitch_shift(samples: &[f32], sample_rate: u32, semitones: f32) -> Vec<f32> {
    if samples.is_empty() || !semitones.is_finite() || semitones.abs() <= PARAMETER_EPSILON {
        return samples.to_vec();
    }

    let ratio = 2.0_f32.powf(semitones / 12.0);
    let Some(stretched_len) = scaled_length(samples.len(), ratio) else {
        return samples.to_vec();
    };
    let stretched = phase_vocoder_stretch(samples, stretched_len, sample_rate);
    linear_resample(&stretched, samples.len())
}

/// Removes silence beyond 50 ms at either edge. Shorter existing silence is preserved.
#[must_use]
pub fn trim_silence(samples: &[f32], sample_rate: u32) -> Vec<f32> {
    let threshold = 10.0_f32.powf(SILENCE_THRESHOLD_DBFS / 20.0);
    let is_active = |sample: &f32| sample.is_finite() && sample.abs() >= threshold;
    let keep = (u64::from(sample_rate).saturating_mul(KEEP_SILENCE_MS) / 1_000)
        .min(usize::MAX as u64) as usize;
    let (Some(first), Some(last)) = (
        samples.iter().position(is_active),
        samples.iter().rposition(is_active),
    ) else {
        // All silence: keep a short stretch, never an empty file.
        return samples[..samples.len().min(keep)].to_vec();
    };
    let start = first.saturating_sub(keep);
    let end = last
        .saturating_add(keep)
        .saturating_add(1)
        .min(samples.len());
    samples[start..end].to_vec()
}

/// Scales the finite peak to -1 dBFS. Empty and silent signals remain safe.
#[must_use]
pub fn peak_normalize(samples: &[f32]) -> Vec<f32> {
    let peak = samples
        .iter()
        .filter(|sample| sample.is_finite())
        .map(|sample| sample.abs() as f64)
        .fold(0.0_f64, f64::max);
    if peak == 0.0 {
        return samples
            .iter()
            .map(|sample| if sample.is_finite() { *sample } else { 0.0 })
            .collect();
    }

    let gain = f64::from(TARGET_PEAK) / peak;
    samples
        .iter()
        .map(|sample| {
            if sample.is_finite() {
                (f64::from(*sample) * gain).clamp(-f64::from(TARGET_PEAK), f64::from(TARGET_PEAK))
                    as f32
            } else {
                0.0
            }
        })
        .collect()
}

fn phase_vocoder_stretch(samples: &[f32], output_len: usize, sample_rate: u32) -> Vec<f32> {
    if samples.is_empty() || output_len == 0 {
        return Vec::new();
    }
    if output_len == samples.len() {
        return samples.to_vec();
    }
    if samples.len() < MIN_PHASE_VOCODER_INPUT || output_len < MIN_PHASE_VOCODER_INPUT {
        return linear_resample(samples, output_len);
    }

    let fft_size = fft_size_for_rate(sample_rate);
    let analysis_hop = fft_size / 4;
    let stretch_factor = output_len as f64 / samples.len() as f64;
    let synthesis_hop = analysis_hop as f64 * stretch_factor;
    let frame_count = samples.len().div_ceil(analysis_hop).saturating_add(1);
    let Some(mut output) = zeroed_vec(output_len) else {
        return linear_resample(samples, output_len);
    };
    let Some(mut weight_sum) = zeroed_vec(output_len) else {
        return linear_resample(samples, output_len);
    };

    let half = fft_size / 2;
    let window: Vec<f32> = (0..fft_size)
        .map(|index| {
            let phase = std::f32::consts::TAU * index as f32 / fft_size as f32;
            0.5 - 0.5 * phase.cos()
        })
        .collect();
    let bins = fft_size / 2 + 1;
    let mut previous_phase = vec![0.0_f32; bins];
    let mut synthesis_phase = vec![0.0_f32; bins];
    let mut spectrum = vec![Complex::new(0.0_f32, 0.0_f32); fft_size];
    let mut planner = FftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(fft_size);
    let inverse = planner.plan_fft_inverse(fft_size);

    for frame in 0..frame_count {
        let input_center = frame.saturating_mul(analysis_hop) as isize;
        let input_start = input_center - half as isize;
        for (index, value) in spectrum.iter_mut().enumerate() {
            let source_index = input_start + index as isize;
            let sample = if source_index >= 0 && (source_index as usize) < samples.len() {
                let value = samples[source_index as usize];
                if value.is_finite() { value } else { 0.0 }
            } else {
                0.0
            };
            *value = Complex::new(sample * window[index], 0.0);
        }
        forward.process(&mut spectrum);

        for bin in 0..bins {
            let magnitude = spectrum[bin].norm();
            let phase = spectrum[bin].arg();
            if frame == 0 {
                synthesis_phase[bin] = phase;
            } else {
                let expected =
                    std::f32::consts::TAU * bin as f32 * analysis_hop as f32 / fft_size as f32;
                let mut deviation = phase - previous_phase[bin] - expected;
                deviation -= std::f32::consts::TAU * (deviation / std::f32::consts::TAU).round();
                synthesis_phase[bin] +=
                    (expected + deviation) * synthesis_hop as f32 / analysis_hop as f32;
            }
            previous_phase[bin] = phase;

            let phase = synthesis_phase[bin];
            let real = magnitude * phase.cos();
            let imaginary = magnitude * phase.sin();
            spectrum[bin] = if bin == 0 || bin == fft_size / 2 {
                Complex::new(real, 0.0)
            } else {
                Complex::new(real, imaginary)
            };
            if bin > 0 && bin < fft_size / 2 {
                spectrum[fft_size - bin] = spectrum[bin].conj();
            }
        }

        inverse.process(&mut spectrum);
        let output_center = (frame as f64 * synthesis_hop).round() as isize;
        let output_start = output_center - half as isize;
        for (index, value) in spectrum.iter().enumerate() {
            let destination = output_start + index as isize;
            if destination >= 0 && (destination as usize) < output_len {
                let destination = destination as usize;
                let window_value = window[index];
                output[destination] += value.re / fft_size as f32 * window_value;
                weight_sum[destination] += window_value * window_value;
            }
        }
    }

    for (sample, weight) in output.iter_mut().zip(weight_sum) {
        if weight > f32::EPSILON {
            *sample /= weight;
        } else {
            *sample = 0.0;
        }
    }
    output
}

fn fft_size_for_rate(sample_rate: u32) -> usize {
    let target = if sample_rate == 0 {
        1_024.0
    } else {
        f64::from(sample_rate) * 0.08
    };
    let bounded = target.clamp(256.0, MAX_FFT_SIZE as f64) as usize;
    bounded.next_power_of_two().min(MAX_FFT_SIZE)
}

fn scaled_length(input_len: usize, factor: f32) -> Option<usize> {
    let output_len = (input_len as f64 * f64::from(factor)).round();
    if !output_len.is_finite() || output_len > usize::MAX as f64 {
        return None;
    }
    Some((output_len as usize).max(1))
}

fn linear_resample(samples: &[f32], output_len: usize) -> Vec<f32> {
    if samples.is_empty() || output_len == 0 {
        return Vec::new();
    }
    if samples.len() == output_len {
        return samples.to_vec();
    }
    let mut output = Vec::new();
    if output.try_reserve_exact(output_len).is_err() {
        return samples.to_vec();
    }
    if output_len == 1 {
        output.push(samples[0]);
        return output;
    }

    let source_scale = (samples.len() - 1) as f64 / (output_len - 1) as f64;
    for index in 0..output_len {
        let source_position = index as f64 * source_scale;
        let left = source_position.floor() as usize;
        let right = (left + 1).min(samples.len() - 1);
        let fraction = (source_position - left as f64) as f32;
        let left_sample = finite_or_zero(samples[left]);
        let right_sample = finite_or_zero(samples[right]);
        output.push(left_sample + (right_sample - left_sample) * fraction);
    }
    output
}

fn zeroed_vec(length: usize) -> Option<Vec<f32>> {
    let mut values = Vec::new();
    values.try_reserve_exact(length).ok()?;
    values.resize(length, 0.0);
    Some(values)
}

fn finite_or_zero(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}
