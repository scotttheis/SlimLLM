//! Clip decoding and resampling for IndexTTS-2 conditioning.

use crate::error::AudioError;
use std::path::Path;

const REFERENCE_RATE: u32 = 22_050;
const FEATURE_RATE: u32 = 16_000;
const MAX_CLIP_SAMPLES: usize = REFERENCE_RATE as usize * 15;

const TORCHAUDIO_LOWPASS_WIDTH: usize = 6;
const TORCHAUDIO_ROLLOFF: f64 = 0.99;
const SOXR_MATCH_WIDTH: usize = 24;
const SOXR_MATCH_ROLLOFF: f64 = 0.96;

/// Resampled mono clip samples used by IndexTTS, at 22,050 Hz and 16,000 Hz.
pub(crate) struct PreparedAudio {
    /// Reference mel input `[N22]`, trimmed to at most 15 seconds.
    pub(crate) audio_22k: Vec<f32>,
    /// Wav2Vec2-BERT and CAMPPlus input `[N16]` from the trimmed 22,050 Hz waveform.
    pub(crate) audio_16k: Vec<f32>,
}

/// Resamples mono audio `[N]` with torchaudio's Hann-windowed sinc kernel.
///
/// The returned length is `ceil(N * target_rate / source_rate)`. For the
/// IndexTTS path this matches torchaudio at 22,050 -> 16,000 Hz.
pub(crate) fn resample_mono(
    samples: &[f32],
    source_rate: u32,
    target_rate: u32,
) -> Result<Vec<f32>, AudioError> {
    let (filter_width, rolloff) = if (source_rate, target_rate) == (24_000, 22_050) {
        (SOXR_MATCH_WIDTH, SOXR_MATCH_ROLLOFF)
    } else {
        (TORCHAUDIO_LOWPASS_WIDTH, TORCHAUDIO_ROLLOFF)
    };
    resample_with_parameters(samples, source_rate, target_rate, filter_width, rolloff)
}

/// Decodes a mono or stereo WAV and prepares `[N22]` and `[N16]` clip audio.
pub(crate) fn prepare_wav(path: &Path) -> Result<PreparedAudio, AudioError> {
    let (samples, rate) = slimllm_sound::wav::read_wav(path)
        .map_err(|error| AudioError::Engine(format!("IndexTTS WAV decode: {error}")))?;
    prepare_audio(&samples, rate)
}

/// Resamples mono `[N]` audio to 22,050 Hz, trims to 15 seconds and derives 16 kHz input.
pub(crate) fn prepare_audio(
    samples: &[f32],
    source_rate: u32,
) -> Result<PreparedAudio, AudioError> {
    if samples.is_empty() {
        return Err(AudioError::Engine(
            "IndexTTS clip audio must contain at least one sample".into(),
        ));
    }
    let mut audio_22k = resample_mono(samples, source_rate, REFERENCE_RATE)?;
    audio_22k.truncate(MAX_CLIP_SAMPLES);
    if audio_22k.is_empty() {
        return Err(AudioError::Engine(
            "IndexTTS clip audio is empty after resampling".into(),
        ));
    }
    let audio_16k = resample_mono(&audio_22k, REFERENCE_RATE, FEATURE_RATE)?;
    Ok(PreparedAudio {
        audio_22k,
        audio_16k,
    })
}

fn resample_with_parameters(
    samples: &[f32],
    source_rate: u32,
    target_rate: u32,
    lowpass_filter_width: usize,
    rolloff: f64,
) -> Result<Vec<f32>, AudioError> {
    if source_rate == 0 || target_rate == 0 {
        return Err(AudioError::Engine(
            "IndexTTS resampling requires nonzero sample rates".into(),
        ));
    }
    if lowpass_filter_width == 0 || !rolloff.is_finite() || rolloff <= 0.0 {
        return Err(AudioError::Engine(
            "IndexTTS resampling requires a positive filter width and rolloff".into(),
        ));
    }
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(AudioError::Engine(
            "IndexTTS resampling requires finite mono samples".into(),
        ));
    }
    if source_rate == target_rate || samples.is_empty() {
        return Ok(samples.to_vec());
    }

    let divisor = gcd(source_rate, target_rate);
    let source = (source_rate / divisor) as usize;
    let target = (target_rate / divisor) as usize;
    let base_frequency = source.min(target) as f64 * rolloff;
    let width = (lowpass_filter_width as f64 * source as f64 / base_frequency).ceil() as usize;
    let taps = width * 2 + source;
    let output_len = (samples.len() as u128 * target as u128).div_ceil(source as u128) as usize;
    let mut output = Vec::with_capacity(output_len);

    for output_index in 0..output_len {
        let phase = output_index % target;
        let source_frame = (output_index / target) * source;
        let mut sum = 0.0_f32;
        for tap in 0..taps {
            let sample_index = source_frame as isize + tap as isize - width as isize;
            if sample_index < 0 || sample_index >= samples.len() as isize {
                continue;
            }
            let offset = tap as f64 - width as f64;
            let time = ((offset / source as f64) - (phase as f64 / target as f64)) * base_frequency;
            let time = time.clamp(-(lowpass_filter_width as f64), lowpass_filter_width as f64);
            let window = (time * std::f64::consts::PI / (2.0 * lowpass_filter_width as f64))
                .cos()
                .powi(2);
            let argument = time * std::f64::consts::PI;
            let sinc = if argument == 0.0 {
                1.0
            } else {
                argument.sin() / argument
            };
            let weight = (sinc * window * (base_frequency / source as f64)) as f32;
            sum = samples[sample_index as usize].mul_add(weight, sum);
        }
        output.push(sum);
    }
    Ok(output)
}

fn gcd(mut lhs: u32, mut rhs: u32) -> u32 {
    while rhs != 0 {
        let remainder = lhs % rhs;
        lhs = rhs;
        rhs = remainder;
    }
    lhs
}
