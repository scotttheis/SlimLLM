//! Export the finished lines of a saved book as one audiobook file.

#[path = "export_process.rs"]
mod process;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use slimllm_core::audio_config::ExportFormat;
use slimllm_sound::resample::resample_mono;
use slimllm_sound::wav::{read_wav, read_wav_info};

use crate::book::{Book, LineStatus};
use crate::error::{AudioError, Result};
use crate::traits::Cancel;

/// Samples converted and written to FFmpeg at a time.
const WRITE_CHUNK_SAMPLES: usize = 16_384;

/// Progress while the decoded PCM is sent to FFmpeg.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportProgress {
    /// Number of finished lines already sent to FFmpeg.
    pub lines_done: usize,
    /// Number of finished lines included in this export.
    pub lines_total: usize,
    /// Overall PCM feed progress, from 0.0 through 1.0.
    pub fraction: f32,
}

/// Summary of a completed export.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportReport {
    pub output: std::path::PathBuf,
    pub sample_rate: u32,
    pub sample_count: usize,
    pub duration_seconds: f64,
    pub lines_exported: usize,
    pub lines_skipped: usize,
}

/// A successful export or a user cancellation. Cancellation is not an error.
#[derive(Clone, Debug, PartialEq)]
pub enum ExportOutcome {
    Completed(ExportReport),
    Cancelled,
}

/// A finished line, checked from its WAV header only.
#[derive(Debug)]
struct PlannedLine {
    line_number: usize,
    path: PathBuf,
    sample_rate: u32,
}

/// What an export will write. Every line's header is checked before FFmpeg starts, so a missing
/// or unreadable file is reported without starting it; the audio itself is decoded, resampled
/// and written one line at a time, so memory stays at about one line however long the book is.
#[derive(Debug)]
struct ExportPlan {
    sample_rate: u32,
    pause_samples: usize,
    lines: Vec<PlannedLine>,
    lines_skipped: usize,
    /// Expected output length, for progress only (resampling may differ by a few samples).
    estimated_samples: f64,
}

/// Exports done lines in book order. The mix rate is the highest rate among those lines.
/// Cancellation is checked while checking headers, between write chunks, and while FFmpeg finishes.
pub fn export_book<F>(
    book: &Book,
    book_dir: &Path,
    output: &Path,
    format: ExportFormat,
    ffmpeg_program: &str,
    cancel: &Cancel,
    progress: F,
) -> Result<ExportOutcome>
where
    F: FnMut(ExportProgress),
{
    export_book_with_command(
        book,
        book_dir,
        output,
        format,
        cancel,
        progress,
        |partial, sample_rate, format, title| {
            process::ffmpeg_command(ffmpeg_program, sample_rate, format, title, partial)
        },
    )
}

fn export_book_with_command<F, P>(
    book: &Book,
    book_dir: &Path,
    output: &Path,
    format: ExportFormat,
    cancel: &Cancel,
    mut progress: P,
    make_command: F,
) -> Result<ExportOutcome>
where
    F: FnOnce(&Path, u32, ExportFormat, &str) -> Command,
    P: FnMut(ExportProgress),
{
    if cancel.is_cancelled() {
        return Ok(ExportOutcome::Cancelled);
    }
    let plan = match plan_export(book, book_dir, cancel) {
        Ok(plan) => plan,
        Err(AudioError::Cancelled) => return Ok(ExportOutcome::Cancelled),
        Err(error) => return Err(error),
    };
    let sample_rate = plan.sample_rate;
    let mut sample_count = 0usize;
    let outcome = process::run_encoder(
        output,
        cancel,
        |partial| make_command(partial, sample_rate, format, &book.name),
        |stdin| stream_plan(&plan, stdin, cancel, &mut progress, &mut sample_count),
    )?;
    if outcome == process::EncoderOutcome::Cancelled {
        return Ok(ExportOutcome::Cancelled);
    }
    Ok(ExportOutcome::Completed(ExportReport {
        output: output.to_path_buf(),
        sample_rate,
        sample_count,
        duration_seconds: sample_count as f64 / f64::from(sample_rate),
        lines_exported: plan.lines.len(),
        lines_skipped: plan.lines_skipped,
    }))
}

/// Why writing the audio stopped early: the encoder's pipe failed, or a line could not be used.
#[derive(Debug)]
enum StreamError {
    Pipe(io::Error),
    Line(AudioError),
}

impl From<io::Error> for StreamError {
    fn from(error: io::Error) -> Self {
        Self::Pipe(error)
    }
}

fn plan_export(book: &Book, book_dir: &Path, cancel: &Cancel) -> Result<ExportPlan> {
    let mut candidates = Vec::new();
    let mut lines_skipped = 0;
    for (index, line) in book.lines.iter().enumerate() {
        if line.status == LineStatus::Done && line.audio.is_some() {
            candidates.push((index + 1, line));
        } else {
            lines_skipped += 1;
        }
    }
    if candidates.is_empty() {
        return Err(AudioError::NoExportableLines);
    }

    let mut lines = Vec::with_capacity(candidates.len());
    for (line_number, line) in candidates {
        if cancel.is_cancelled() {
            return Err(AudioError::Cancelled);
        }
        let Some(audio) = line.audio.as_deref() else {
            lines_skipped += 1;
            continue;
        };
        let path = book_dir.join(audio);
        if !path.is_file() {
            return Err(AudioError::ExportLine {
                line_number,
                reason: "audio file is missing".into(),
            });
        }
        let info = read_wav_info(&path).map_err(|error| AudioError::ExportLine {
            line_number,
            reason: error.to_string(),
        })?;
        if info.frames == 0 {
            return Err(empty_line(line_number));
        }
        lines.push((
            PlannedLine {
                line_number,
                path,
                sample_rate: info.sample_rate,
            },
            info.frames,
        ));
    }
    let Some(sample_rate) = lines.iter().map(|(line, _)| line.sample_rate).max() else {
        return Err(AudioError::NoExportableLines);
    };
    let pause_samples = samples_for_milliseconds(book.settings.pause_line_ms, sample_rate)?;
    let estimated_samples = lines
        .iter()
        .map(|(line, frames)| *frames as f64 * f64::from(sample_rate) / f64::from(line.sample_rate))
        .sum::<f64>()
        + pause_samples as f64 * lines.len().saturating_sub(1) as f64;
    Ok(ExportPlan {
        sample_rate,
        pause_samples,
        lines: lines.into_iter().map(|(line, _)| line).collect(),
        lines_skipped,
        estimated_samples,
    })
}

/// Decodes, resamples and writes each line in turn, with the book's pause between lines (none
/// after the last). Counts the samples written into `written`.
fn stream_plan(
    plan: &ExportPlan,
    out: &mut dyn Write,
    cancel: &Cancel,
    progress: &mut dyn FnMut(ExportProgress),
    written: &mut usize,
) -> std::result::Result<bool, StreamError> {
    let lines_total = plan.lines.len();
    let silence = vec![0.0f32; plan.pause_samples.min(WRITE_CHUNK_SAMPLES)];
    for (index, line) in plan.lines.iter().enumerate() {
        if cancel.is_cancelled() {
            return Ok(false);
        }
        let samples = decode_line(line, plan.sample_rate).map_err(StreamError::Line)?;
        if !write_samples(out, &samples, cancel, written)? {
            return Ok(false);
        }
        drop(samples);
        if index + 1 < lines_total {
            let mut left = plan.pause_samples;
            while left > 0 {
                let count = left.min(silence.len());
                if !write_samples(out, &silence[..count], cancel, written)? {
                    return Ok(false);
                }
                left -= count;
            }
        }
        let fraction = if index + 1 == lines_total {
            1.0
        } else {
            (*written as f64 / plan.estimated_samples).min(1.0) as f32
        };
        progress(ExportProgress {
            lines_done: index + 1,
            lines_total,
            fraction,
        });
    }
    Ok(!cancel.is_cancelled())
}

fn decode_line(line: &PlannedLine, sample_rate: u32) -> Result<Vec<f32>> {
    let line_error = |reason: String| AudioError::ExportLine {
        line_number: line.line_number,
        reason,
    };
    let (samples, rate) = read_wav(&line.path).map_err(|error| line_error(error.to_string()))?;
    if samples.is_empty() {
        return Err(empty_line(line.line_number));
    }
    if rate != line.sample_rate {
        return Err(line_error("audio file changed during the export".into()));
    }
    if rate == sample_rate {
        return Ok(samples);
    }
    let samples = resample_mono(&samples, rate, sample_rate)
        .map_err(|error| line_error(format!("could not resample audio: {error}")))?;
    if samples.is_empty() {
        return Err(line_error(
            "audio file contains no samples after resampling".into(),
        ));
    }
    Ok(samples)
}

/// Writes little-endian f32 samples in bounded chunks, checking for cancel between chunks.
fn write_samples(
    out: &mut dyn Write,
    samples: &[f32],
    cancel: &Cancel,
    written: &mut usize,
) -> io::Result<bool> {
    let mut bytes = Vec::with_capacity(samples.len().min(WRITE_CHUNK_SAMPLES) * 4);
    for chunk in samples.chunks(WRITE_CHUNK_SAMPLES) {
        if cancel.is_cancelled() {
            return Ok(false);
        }
        bytes.clear();
        for sample in chunk {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        out.write_all(&bytes)?;
        *written += chunk.len();
    }
    Ok(true)
}

fn empty_line(line_number: usize) -> AudioError {
    AudioError::ExportLine {
        line_number,
        reason: "audio file contains no samples".into(),
    }
}

fn samples_for_milliseconds(milliseconds: u32, sample_rate: u32) -> Result<usize> {
    let sample_numerator = u64::from(milliseconds) * u64::from(sample_rate);
    let rounded_samples = (sample_numerator + 500) / 1_000;
    usize::try_from(rounded_samples)
        .map_err(|_| AudioError::ExportPcm("the pause is too long to export".into()))
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
