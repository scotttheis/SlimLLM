//! A WAV file as the microphone (`input_device = "file:<path>"`), for tests and the automated
//! acceptance run. Limits follow the design notes §3 Safety: at most 60 s and 50 MB.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread::JoinHandle;
use std::time::Duration;

use slimllm_sound::resample::resample_mono;
use slimllm_sound::wav::read_wav;

use crate::error::{Result, VoiceError};
use crate::traits::{AudioIn, FRAME_SAMPLES, INPUT_RATE};

pub const MAX_WAV_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_WAV_SECONDS: usize = 60;

/// Plays a WAV file into the microphone channel as 16 kHz mono frames.
pub struct FileMic {
    samples: Vec<f32>,
    realtime: bool,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl FileMic {
    /// Reads and converts the file now, so a bad file fails at start-up and not mid-run.
    /// `realtime` paces frames at their natural rate (32 ms each); tests turn it off.
    pub fn open(path: &Path, realtime: bool) -> Result<Self> {
        let size = std::fs::metadata(path)
            .map_err(|source| VoiceError::Io {
                path: path.to_path_buf(),
                source,
            })?
            .len();
        if size > MAX_WAV_BYTES {
            return Err(VoiceError::Input(format!(
                "'{}' is {size} bytes; the limit is {MAX_WAV_BYTES}",
                path.display()
            )));
        }
        let (samples, rate) = read_wav(path)?;
        let samples = if rate == INPUT_RATE {
            samples
        } else {
            resample_mono(&samples, rate, INPUT_RATE)?
        };
        if samples.len() > MAX_WAV_SECONDS * INPUT_RATE as usize {
            return Err(VoiceError::Input(format!(
                "'{}' is longer than {MAX_WAV_SECONDS} seconds",
                path.display()
            )));
        }
        Ok(Self {
            samples,
            realtime,
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        })
    }

    /// Frames the whole clip produces (the last one is zero-padded).
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.samples.len().div_ceil(FRAME_SAMPLES)
    }
}

impl AudioIn for FileMic {
    fn start(&mut self, frames: SyncSender<[f32; FRAME_SAMPLES]>) -> Result<()> {
        if self.worker.is_some() {
            return Err(VoiceError::Device(
                "the file microphone is already running".into(),
            ));
        }
        self.stop.store(false, Ordering::SeqCst);
        let samples = self.samples.clone();
        let stop = Arc::clone(&self.stop);
        let pace = self
            .realtime
            .then(|| Duration::from_secs_f64(FRAME_SAMPLES as f64 / f64::from(INPUT_RATE)));
        self.worker = Some(std::thread::spawn(move || {
            for chunk in samples.chunks(FRAME_SAMPLES) {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                let mut frame = [0.0f32; FRAME_SAMPLES];
                frame[..chunk.len()].copy_from_slice(chunk);
                if let Some(pace) = pace {
                    // Real-time source: a full channel means a slow consumer, so this frame is
                    // dropped (a microphone never waits for its reader).
                    if let Err(std::sync::mpsc::TrySendError::Disconnected(_)) =
                        frames.try_send(frame)
                    {
                        return;
                    }
                    std::thread::sleep(pace);
                } else if frames.send(frame).is_err() {
                    // Test mode: lose nothing, wait for the reader.
                    return;
                }
            }
        }));
        Ok(())
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for FileMic {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
#[path = "file_in_tests.rs"]
mod tests;
