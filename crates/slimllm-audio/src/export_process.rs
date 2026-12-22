use std::fs;
use std::io::{self, Read as _};
use std::path::Path;
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use slimllm_core::audio_config::ExportFormat;
use slimllm_core::engine::process::hide_std;

use crate::error::{AudioError, Result};
use crate::traits::Cancel;

use super::StreamError;
#[path = "export_temp.rs"]
mod temp;
use temp::PartialOutput;

const STDERR_TAIL_BYTES: usize = 16 * 1024;
const STDERR_TAIL_LINES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EncoderOutcome {
    Completed,
    Cancelled,
}

pub(super) fn ffmpeg_command(
    program: &str,
    sample_rate: u32,
    format: ExportFormat,
    title: &str,
    partial: &Path,
) -> Command {
    let mut command = Command::new(if program.is_empty() {
        "ffmpeg"
    } else {
        program
    });
    command
        .arg("-y")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-f")
        .arg("f32le")
        .arg("-ar")
        .arg(sample_rate.to_string())
        .arg("-ac")
        .arg("1")
        .arg("-i")
        .arg("pipe:0")
        .arg("-metadata")
        .arg(format!("title={title}"));
    match format {
        ExportFormat::Mp3 => {
            command
                .arg("-c:a")
                .arg("libmp3lame")
                .arg("-q:a")
                .arg("2")
                .arg("-f")
                .arg("mp3");
        }
        ExportFormat::M4b => {
            command
                .arg("-c:a")
                .arg("aac")
                .arg("-b:a")
                .arg("64k")
                .arg("-f")
                .arg("ipod");
        }
    }
    command.arg(partial);
    command
}

/// Starts FFmpeg, lets `feed` write the audio to it (`Ok(false)` = cancelled), and keeps the
/// output only if FFmpeg finished cleanly. A line error from `feed` stops FFmpeg and is returned
/// as it is.
pub(super) fn run_encoder<F, W>(
    output: &Path,
    cancel: &Cancel,
    make_command: F,
    feed: W,
) -> Result<EncoderOutcome>
where
    F: FnOnce(&Path) -> Command,
    W: FnOnce(&mut dyn io::Write) -> std::result::Result<bool, StreamError>,
{
    if cancel.is_cancelled() {
        return Ok(EncoderOutcome::Cancelled);
    }
    let mut partial =
        PartialOutput::create(output).map_err(|error| output_error(output, error.to_string()))?;
    if cancel.is_cancelled() {
        return Ok(EncoderOutcome::Cancelled);
    }

    let mut command = make_command(partial.path());
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    hide_std(&mut command);
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            AudioError::FfmpegNotFound
        } else {
            output_error(output, format!("could not start FFmpeg: {error}"))
        }
    })?;

    let stderr = match child.stderr.take() {
        Some(stderr) => stderr,
        None => {
            stop_child(&mut child);
            return Err(output_error(
                output,
                "FFmpeg did not provide an error stream".into(),
            ));
        }
    };
    let stderr_thread = match spawn_stderr_reader(stderr) {
        Ok(thread) => thread,
        Err(error) => {
            stop_child(&mut child);
            return Err(output_error(
                output,
                format!("could not read FFmpeg errors: {error}"),
            ));
        }
    };
    let mut stdin = match child.stdin.take() {
        Some(stdin) => stdin,
        None => {
            stop_child(&mut child);
            let _ = finish_stderr(stderr_thread);
            return Err(output_error(
                output,
                "FFmpeg did not accept audio input".into(),
            ));
        }
    };

    let feed_result = feed(&mut stdin);
    drop(stdin);
    if cancel.is_cancelled() || matches!(feed_result, Ok(false)) {
        stop_child(&mut child);
        let _ = finish_stderr(stderr_thread);
        return Ok(EncoderOutcome::Cancelled);
    }
    if let Err(StreamError::Line(error)) = feed_result {
        stop_child(&mut child);
        let _ = finish_stderr(stderr_thread);
        return Err(error);
    }
    if let Err(StreamError::Pipe(error)) = feed_result {
        stop_child(&mut child);
        let stderr = finish_stderr(stderr_thread);
        if cancel.is_cancelled() {
            return Ok(EncoderOutcome::Cancelled);
        }
        if !stderr.is_empty() {
            return Err(AudioError::FfmpegFailed { stderr });
        }
        return Err(output_error(output, error.to_string()));
    }

    let status = match wait_for_exit(&mut child, cancel) {
        Ok(Some(status)) => status,
        Ok(None) => {
            let _ = finish_stderr(stderr_thread);
            return Ok(EncoderOutcome::Cancelled);
        }
        Err(error) => {
            stop_child(&mut child);
            let _ = finish_stderr(stderr_thread);
            return Err(output_error(
                output,
                format!("could not finish FFmpeg: {error}"),
            ));
        }
    };
    let stderr = finish_stderr(stderr_thread);
    if !status.success() {
        return Err(AudioError::FfmpegFailed {
            stderr: if stderr.is_empty() {
                "No error details were reported.".into()
            } else {
                stderr
            },
        });
    }
    let metadata = fs::metadata(partial.path()).map_err(|error| {
        output_error(output, format!("FFmpeg did not create its output: {error}"))
    })?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(output_error(output, "FFmpeg created an empty file".into()));
    }
    partial
        .commit(output)
        .map_err(|error| output_error(output, error.to_string()))?;
    Ok(EncoderOutcome::Completed)
}

fn wait_for_exit(child: &mut Child, cancel: &Cancel) -> io::Result<Option<ExitStatus>> {
    loop {
        if cancel.is_cancelled() {
            stop_child(child);
            return Ok(None);
        }
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn spawn_stderr_reader(stderr: ChildStderr) -> io::Result<JoinHandle<io::Result<Vec<u8>>>> {
    thread::Builder::new()
        .name("slimllm-ffmpeg-stderr".into())
        .spawn(move || {
            let mut stderr = stderr;
            let mut tail = Vec::new();
            let mut buffer = [0; 1_024];
            loop {
                let count = stderr.read(&mut buffer)?;
                if count == 0 {
                    return Ok(tail);
                }
                tail.extend_from_slice(&buffer[..count]);
                if tail.len() > STDERR_TAIL_BYTES {
                    let excess = tail.len() - STDERR_TAIL_BYTES;
                    tail.drain(..excess);
                }
            }
        })
}

fn finish_stderr(reader: JoinHandle<io::Result<Vec<u8>>>) -> String {
    match reader.join() {
        Ok(Ok(bytes)) => summarize_stderr(&bytes),
        Ok(Err(error)) => format!("Could not read FFmpeg error output: {error}"),
        Err(_) => "Could not read FFmpeg error output.".into(),
    }
}

fn summarize_stderr(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let start = lines.len().saturating_sub(STDERR_TAIL_LINES);
    lines[start..].join("\n")
}

fn output_error(path: &Path, reason: String) -> AudioError {
    AudioError::ExportOutput {
        path: path.to_path_buf(),
        reason,
    }
}
