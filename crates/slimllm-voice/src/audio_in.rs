//! The real microphone for the voice runtime: `slimllm-sound`'s capture behind [`AudioIn`].
//! When the consumer is slow the newest frame is dropped and counted (the audio callback
//! itself already drops its oldest samples first). When the microphone changes, the capture moves
//! to the current one by itself; until there is one the receiver gets silence.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};

use slimllm_sound::MicCapture;

use crate::error::{Result, VoiceError};
use crate::traits::{AudioIn, FRAME_SAMPLES};

pub struct MicIn {
    device: String,
    capture: Option<MicCapture>,
    dropped_frames: Arc<AtomicU64>,
}

impl MicIn {
    /// `device` empty means the default microphone; it is also used while a named one is not
    /// connected.
    #[must_use]
    pub fn new(device: &str) -> Self {
        Self {
            device: device.to_string(),
            capture: None,
            dropped_frames: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Frames dropped because the receiver could not keep up.
    #[must_use]
    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    /// True while there is no microphone to hear.
    pub fn is_lost(&self) -> bool {
        self.capture.as_ref().is_some_and(MicCapture::is_lost)
    }
}

const _: () = assert!(FRAME_SAMPLES == slimllm_sound::CAPTURE_FRAME);

impl AudioIn for MicIn {
    fn start(&mut self, frames: SyncSender<[f32; FRAME_SAMPLES]>) -> Result<()> {
        if self.capture.is_some() {
            return Ok(());
        }
        let dropped = self.dropped_frames.clone();
        let capture = MicCapture::start(&self.device, move |frame| match frames.try_send(*frame) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                dropped.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        })
        .map_err(|error| VoiceError::Device(error.to_string()))?;
        self.capture = Some(capture);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(mut capture) = self.capture.take() {
            capture.stop();
        }
    }
}

impl Drop for MicIn {
    fn drop(&mut self) {
        self.stop();
    }
}
