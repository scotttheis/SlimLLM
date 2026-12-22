//! Mono WAV reading and writing using Hound.

use std::path::{Path, PathBuf};

use crate::SoundError;

/// Rate and length of a WAV file, read from its header only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WavInfo {
    pub sample_rate: u32,
    /// Mono samples `read_wav` will return (one per frame).
    pub frames: usize,
}

/// Reads only the header and applies the same format checks as `read_wav`, so a caller can
/// check many files before decoding any of them. Bad sample values are found only by `read_wav`.
pub fn read_wav_info(path: &Path) -> Result<WavInfo, SoundError> {
    let reader = open_reader(path)?;
    let spec = reader.spec();
    let channels = check_spec(path, spec)?;
    let values = reader.len() as usize;
    if !values.is_multiple_of(channels) {
        return Err(incomplete_frame(path));
    }
    Ok(WavInfo {
        sample_rate: spec.sample_rate,
        frames: values / channels,
    })
}

fn open_reader(
    path: &Path,
) -> Result<hound::WavReader<std::io::BufReader<std::fs::File>>, SoundError> {
    hound::WavReader::open(path).map_err(|source| SoundError::WavRead {
        path: path.to_path_buf(),
        source,
    })
}

/// Checks channels, rate and sample format; returns the channel count.
fn check_spec(path: &Path, spec: hound::WavSpec) -> Result<usize, SoundError> {
    let channels = usize::from(spec.channels);
    if !(channels == 1 || channels == 2) || spec.sample_rate == 0 {
        return Err(SoundError::InvalidInput(format!(
            "WAV file '{}' must have one or two channels and a nonzero sample rate",
            path.display()
        )));
    }
    match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Int, 16) | (hound::SampleFormat::Float, 32) => Ok(channels),
        _ => Err(bad_format(path)),
    }
}

fn bad_format(path: &Path) -> SoundError {
    SoundError::InvalidInput(format!(
        "WAV file '{}' must contain 16-bit PCM or 32-bit float samples",
        path.display()
    ))
}

fn incomplete_frame(path: &Path) -> SoundError {
    SoundError::InvalidInput(format!(
        "WAV file '{}' ends in an incomplete audio frame",
        path.display()
    ))
}

/// Reads a 16-bit PCM or 32-bit float WAV and mixes stereo audio to mono.
pub fn read_wav(path: &Path) -> Result<(Vec<f32>, u32), SoundError> {
    let mut reader = open_reader(path)?;
    let spec = reader.spec();
    let channels = check_spec(path, spec)?;

    let samples = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Int, 16) => reader
            .samples::<i16>()
            .map(|sample| sample.map(|value| f32::from(value) / 32_768.0))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source| SoundError::WavRead {
                path: path.to_path_buf(),
                source,
            })?,
        (hound::SampleFormat::Float, 32) => reader
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source| SoundError::WavRead {
                path: path.to_path_buf(),
                source,
            })?,
        _ => return Err(bad_format(path)),
    };

    if samples.len() % channels != 0 {
        return Err(incomplete_frame(path));
    }
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(SoundError::InvalidInput(format!(
            "WAV file '{}' contains a non-finite sample",
            path.display()
        )));
    }

    let mono = if channels == 1 {
        samples
    } else {
        samples
            .as_chunks::<2>()
            .0
            .iter()
            .map(|frame| (frame[0] + frame[1]) * 0.5)
            .collect()
    };
    Ok((mono, spec.sample_rate))
}

/// Writes mono audio as 16-bit PCM, clipping samples to the WAV range.
pub fn write_wav(path: &Path, sample_rate: u32, samples: &[f32]) -> Result<(), SoundError> {
    if sample_rate == 0 {
        return Err(SoundError::InvalidInput(
            "sample rate must be greater than zero".into(),
        ));
    }
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(SoundError::InvalidInput(
            "samples must be finite numbers".into(),
        ));
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer =
        hound::WavWriter::create(path, spec).map_err(|source| wav_write_error(path, source))?;
    for sample in samples {
        let scaled = (sample.clamp(-1.0, 1.0) * 32_768.0)
            .round()
            .clamp(f32::from(i16::MIN), f32::from(i16::MAX));
        writer
            .write_sample(scaled as i16)
            .map_err(|source| wav_write_error(path, source))?;
    }
    writer
        .finalize()
        .map_err(|source| wav_write_error(path, source))
}

fn wav_write_error(path: &Path, source: hound::Error) -> SoundError {
    SoundError::WavWrite {
        path: PathBuf::from(path),
        source,
    }
}
