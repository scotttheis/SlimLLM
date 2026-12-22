//! Reading and writing WAV files (mono f32 in memory, 16-bit PCM on disk).

use std::path::Path;

use crate::error::{AudioError, Result};

/// Writes mono samples (clamped to -1..1) as a 16-bit PCM WAV.
pub fn write_wav(path: &Path, sample_rate: u32, samples: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(wav_error(path))?;
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
        writer.write_sample(value).map_err(wav_error(path))?;
    }
    writer.finalize().map_err(wav_error(path))
}

/// Reads a WAV (8-32 bit integer or 32-bit float) and mixes it down to mono.
pub fn read_wav(path: &Path) -> Result<(Vec<f32>, u32)> {
    let mut reader = hound::WavReader::open(path).map_err(wav_error(path))?;
    let spec = reader.spec();
    let channels = usize::from(spec.channels.max(1));
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<std::result::Result<_, _>>()
            .map_err(wav_error(path))?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(8, 32) - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|sample| sample.map(|value| value as f32 * scale))
                .collect::<std::result::Result<_, _>>()
                .map_err(wav_error(path))?
        }
    };
    let mono = interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect();
    Ok((mono, spec.sample_rate))
}

fn wav_error(path: &Path) -> impl Fn(hound::Error) -> AudioError + '_ {
    move |error| AudioError::Engine(format!("WAV file '{}': {error}", path.display()))
}

#[cfg(test)]
#[path = "wavio_tests.rs"]
mod tests;
