//! Synthesis and staged WAV output for a single generation line.

use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::book::BookSettings;
use crate::session::Session;
use crate::traits::{Cancel, SpeakRequest, SpeechEngine};
use crate::wavio::write_wav;
use crate::worker::{MAX_CHARS, PostProcess};
use crate::worker_plan::PlannedLine;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) struct GeneratedLine {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub seconds: f64,
    pub check: bool,
}

pub(super) enum SynthesisResult {
    Generated(GeneratedLine),
    Failed(String),
    Cancelled,
    Empty,
}

pub(super) fn synthesize_line(
    engine: &mut dyn SpeechEngine,
    line: &PlannedLine,
    settings: &BookSettings,
    cancel: &Cancel,
    post_process: &dyn PostProcess,
    check_range: (f32, f32),
    sample_rate: u32,
) -> SynthesisResult {
    let trimmed = line.text.trim();
    if trimmed.is_empty() {
        return SynthesisResult::Empty;
    }
    let narrator = match &line.narrator {
        Some(Ok(narrator)) => narrator,
        Some(Err(error)) => return SynthesisResult::Failed(error.clone()),
        None => {
            return SynthesisResult::Failed(
                "Narrator settings are unavailable for this line.".into(),
            );
        }
    };
    if sample_rate == 0 {
        return SynthesisResult::Failed(
            "The speech engine reported an invalid sample rate.".into(),
        );
    }

    let parts = crate::split::split_long(trimmed, MAX_CHARS);
    let pause_samples =
        (u64::from(settings.pause_sentence_ms).saturating_mul(u64::from(sample_rate)) / 1_000)
            .min(usize::MAX as u64) as usize;
    let mut samples = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        if cancel.is_cancelled() {
            return SynthesisResult::Cancelled;
        }
        if index > 0 && pause_samples > 0 {
            if samples.try_reserve(pause_samples).is_err() {
                return SynthesisResult::Failed(
                    "There is not enough memory for the sentence pause.".into(),
                );
            }
            samples.resize(samples.len().saturating_add(pause_samples), 0.0);
        }
        let request = SpeakRequest {
            text: part,
            voice: &narrator.voice,
            speed: narrator.speed,
            style: narrator.style.as_deref(),
            seed: None,
        };
        let result = engine.synthesize(&request, cancel, &mut |chunk| {
            samples.extend_from_slice(chunk);
        });
        match result {
            Ok(()) => {}
            Err(crate::AudioError::Cancelled) => return SynthesisResult::Cancelled,
            Err(error) => return SynthesisResult::Failed(error.to_string()),
        }
    }
    if cancel.is_cancelled() {
        return SynthesisResult::Cancelled;
    }

    // An engine with native speed already spoke at the narrator's speed; stretching again
    // would apply it twice. Pitch, trim and normalise still run.
    let samples = if engine.info().native_speed {
        let mut at_speed = narrator.clone();
        at_speed.speed = 1.0;
        post_process.process(samples, sample_rate, &at_speed)
    } else {
        post_process.process(samples, sample_rate, narrator)
    };
    if cancel.is_cancelled() {
        return SynthesisResult::Cancelled;
    }
    let seconds = samples.len() as f64 / f64::from(sample_rate);
    let chars = trimmed.chars().count().max(1) as f32;
    let seconds_per_char = seconds as f32 / chars;
    let check = seconds_per_char < check_range.0 || seconds_per_char > check_range.1;
    if check {
        tracing::warn!(
            line_id = %line.id,
            seconds_per_char,
            "Generated audio needs a check"
        );
    }
    SynthesisResult::Generated(GeneratedLine {
        samples,
        sample_rate,
        seconds,
        check,
    })
}

pub(super) struct TempWav {
    path: PathBuf,
}

impl TempWav {
    pub fn write(target: &Path, sample_rate: u32, samples: &[f32]) -> Result<Self, String> {
        let parent = target
            .parent()
            .ok_or_else(|| "The audio file has no parent folder.".to_owned())?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let path = reserve_temp_path(parent)?;
        let staged = Self { path };
        if let Err(error) = write_wav(&staged.path, sample_rate, samples) {
            return Err(error.to_string());
        }
        Ok(staged)
    }

    /// Called while the session is locked so an edit cannot race the final replacement.
    pub fn commit(self, target: &Path) -> Result<(), String> {
        fs::rename(&self.path, target).map_err(|error| error.to_string())
    }
}

impl Drop for TempWav {
    fn drop(&mut self) {
        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(path = %self.path.display(), %error, "could not remove staged WAV");
            }
        }
    }
}

fn reserve_temp_path(parent: &Path) -> Result<PathBuf, String> {
    for _ in 0..64 {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(
            ".slimllm-audio-{}-{sequence}.wav.tmp",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                drop(file);
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("Could not reserve a temporary audio file.".into())
}

pub(super) enum CommitResult {
    Done,
    Skipped,
    Cancelled,
}

pub(super) fn commit_generated_line(
    session: &mut Session,
    line: &PlannedLine,
    generated: &GeneratedLine,
    engine_id: &str,
    cancel: &Cancel,
    staged: TempWav,
) -> Result<CommitResult, String> {
    if cancel.is_cancelled() {
        return Ok(CommitResult::Cancelled);
    }
    if !crate::worker_plan::still_matches(session, line) {
        return Ok(CommitResult::Skipped);
    }
    let target = match (&line.target_path, session.audio_path(&line.id)) {
        (Some(expected), Ok(actual)) if expected == &actual => actual,
        _ => return Ok(CommitResult::Skipped),
    };
    staged.commit(&target)?;
    let narrator_name = line.assigned_narrator.clone();
    session
        .record_line_done(
            &line.id,
            narrator_name,
            engine_id.to_owned(),
            generated.seconds,
        )
        .map_err(|error| error.to_string())?;
    Ok(CommitResult::Done)
}

pub(super) enum FailureResult {
    Recorded,
    Skipped,
    Cancelled,
}

pub(super) fn record_line_failure(
    session: &mut Session,
    line: &PlannedLine,
    error: &str,
    cancel: &Cancel,
) -> Result<FailureResult, String> {
    if cancel.is_cancelled() {
        return Ok(FailureResult::Cancelled);
    }
    if !crate::worker_plan::still_matches(session, line) {
        return Ok(FailureResult::Skipped);
    }
    session
        .record_line_failure(&line.id, error)
        .map_err(|error| error.to_string())?;
    Ok(FailureResult::Recorded)
}
