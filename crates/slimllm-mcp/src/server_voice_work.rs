//! The blocking work behind the Voice MCP tools: speaking, recording and the prepare report.
//! Runs on a blocking thread; the tools in `server_voice` validate input first.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

use serde_json::json;
use slimllm_core::voice_config::VoiceConfig;
use slimllm_voice::prepare::Outcome;
use slimllm_voice::traits::{Cancel, FRAME_SAMPLES, INPUT_RATE, VoiceId};

use crate::server_voice::VoiceToolOptions;

/// Longest recording one call may make.
pub(crate) const MAX_RECORD_SECONDS: u32 = 120;

/// Records `seconds` from the configured microphone (16 kHz mono). A file microphone that ends
/// sooner ends the recording.
pub(crate) fn record(
    options: &VoiceToolOptions,
    config: &VoiceConfig,
    seconds: u32,
) -> Result<Vec<f32>, String> {
    let mut mic = options
        .factory
        .audio_in(config)
        .map_err(|e| format!("cannot open the microphone: {e}"))?;
    let wanted = seconds as usize * INPUT_RATE as usize;
    // Room for the whole recording: a source that hands its frames over inside `start`
    // (a file standing in for the microphone) must never block on a full queue.
    let (tx, rx) = sync_channel::<[f32; FRAME_SAMPLES]>(wanted / FRAME_SAMPLES + 8);
    mic.start(tx)
        .map_err(|e| format!("cannot start the microphone: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(u64::from(seconds) + 5);
    let mut pcm = Vec::with_capacity(wanted);
    while pcm.len() < wanted && Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(frame) => pcm.extend_from_slice(&frame),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    mic.stop();
    pcm.truncate(wanted);
    Ok(pcm)
}
pub(crate) fn outcome_json(outcome: &Outcome) -> serde_json::Value {
    match outcome {
        Outcome::Prepared { name } => json!({"result": "prepared", "name": name}),
        Outcome::Exists { name } => {
            json!({"result": "kept", "name": name, "reason": "already prepared; force replaces it"})
        }
        Outcome::Skipped { source, reason } => {
            json!({"result": "skipped", "source": source.display().to_string(), "reason": reason})
        }
    }
}

pub(crate) struct Spoken {
    pub(crate) message: String,
    seconds: f32,
    output: Option<PathBuf>,
}

impl Spoken {
    pub(crate) fn json(&self) -> serde_json::Value {
        json!({
            "audio_seconds": self.seconds,
            "output": self.output.as_ref().map(|p| p.display().to_string()),
            "played": self.output.is_none(),
        })
    }
}

pub(crate) fn say(
    options: &VoiceToolOptions,
    config: &VoiceConfig,
    text: &str,
    voice: &str,
    output: Option<&Path>,
) -> Result<Spoken, String> {
    let mut tts = options
        .factory
        .tts(config)
        .map_err(|e| format!("cannot load the speaking model: {e}"))?;
    let rate = tts.sample_rate();
    let speakers = match output {
        Some(_) => None,
        None => Some(
            options
                .factory
                .audio_out(config)
                .map_err(|e| format!("cannot open the speakers: {e}"))?,
        ),
    };
    let mut samples: Vec<f32> = Vec::new();
    let mut count = 0usize;
    let mut play_error = None;
    let mut sink = |chunk: &[f32]| {
        count += chunk.len();
        match &speakers {
            Some(out) => {
                if let Err(e) = out.play(chunk, rate) {
                    play_error.get_or_insert(e.to_string());
                }
            }
            None => samples.extend_from_slice(chunk),
        }
    };
    tts.synthesize(text, &VoiceId::new(voice), &Cancel::new(), &mut sink)
        .map_err(|e| match e {
            slimllm_voice::VoiceError::UnknownVoice(name) => {
                format!("Unknown voice '{name}'; see voice_list.")
            }
            other => other.to_string(),
        })?;
    if let Some(message) = play_error {
        return Err(format!("the speakers failed: {message}"));
    }
    let seconds = count as f32 / rate as f32;
    if let Some(path) = output {
        slimllm_voice::sound::wav::write_wav(path, rate, &samples)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        return Ok(Spoken {
            message: format!("Wrote {} ({seconds:.1} s of speech).", path.display()),
            seconds,
            output: Some(path.to_path_buf()),
        });
    }
    if let Some(out) = speakers {
        // Return when it has been heard; a device still busy well after that has stalled,
        // so it is stopped rather than left holding the speakers.
        let deadline = Instant::now() + Duration::from_secs_f32(seconds + 3.0);
        while out.is_playing() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        if out.is_playing() {
            out.stop();
        }
    }
    Ok(Spoken {
        message: format!("Spoke {seconds:.1} s of speech with the voice '{voice}'."),
        seconds,
        output: None,
    })
}

/// A path the caller gave, which must be absolute.
pub(crate) fn absolute(path: &str, what: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(format!("{what} must be a full path."))
    }
}
