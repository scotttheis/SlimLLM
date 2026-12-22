//! One `SpeechEngine` around any `any_tts` model. What differs per engine (how a request is
//! built, which voices exist) is passed in; cancel, error and sample handling is shared.

use any_tts::{SynthesisRequest, TtsError, TtsModel};

use crate::error::AudioError;
use crate::traits::{Cancel, EngineInfo, SpeakRequest, SpeechEngine};

/// Turns our request into the library's. Returns `UnknownVoice` or `Engine` errors with a
/// message that says what to do.
pub type BuildRequest =
    Box<dyn Fn(&SpeakRequest, &[String]) -> Result<SynthesisRequest, AudioError> + Send>;

pub struct AnyTtsEngine {
    info: EngineInfo,
    model: Box<dyn TtsModel>,
    voices: Vec<String>,
    build: BuildRequest,
    // Fields drop in declaration order: synchronize after all model tensors queue
    // their asynchronous CUDA frees, before releasing the last device reference.
    pub(super) cleanup: Option<DeviceCleanup>,
}

pub(super) struct DeviceCleanup(pub candle_core::Device);

impl Drop for DeviceCleanup {
    fn drop(&mut self) {
        if let Err(error) = self.0.synchronize() {
            tracing::warn!(%error, "Audio device cleanup did not synchronize");
        }
    }
}

impl AnyTtsEngine {
    pub fn new(
        info: EngineInfo,
        model: Box<dyn TtsModel>,
        voices: Vec<String>,
        build: BuildRequest,
    ) -> Self {
        Self {
            info,
            model,
            voices,
            build,
            cleanup: None,
        }
    }
}

impl SpeechEngine for AnyTtsEngine {
    fn info(&self) -> &EngineInfo {
        &self.info
    }

    fn presets(&self) -> Vec<String> {
        self.voices.clone()
    }

    fn synthesize(
        &mut self,
        req: &SpeakRequest,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<(), AudioError> {
        if cancel.is_cancelled() {
            return Err(AudioError::Cancelled);
        }
        let request = (self.build)(req, &self.voices)?;
        // The library calls back once per chunk (Kokoro: per sentence group; the others: once
        // for the whole line). Stopping is checked in the callback, so it takes effect at the
        // next chunk boundary and no audio of a cancelled chunk reaches the sink.
        let outcome = self.model.synthesize_stream(&request, &mut |chunk| {
            if cancel.is_cancelled() {
                return Err(TtsError::ModelError("cancelled".into()));
            }
            sink(&chunk.samples);
            Ok(())
        });
        match outcome {
            Ok(()) if cancel.is_cancelled() => Err(AudioError::Cancelled),
            Ok(()) => Ok(()),
            Err(_) if cancel.is_cancelled() => Err(AudioError::Cancelled),
            Err(error) => Err(AudioError::Engine(error.to_string())),
        }
    }
}

#[cfg(test)]
#[path = "adapter_tests.rs"]
mod tests;
