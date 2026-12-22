//! Small shared pieces for Audio model and lease operations.

use std::sync::{Arc, Mutex};

use slimllm_audio::lease::{self as gpu, Clock, EngineHost, GpuProbe, TakenGpu};
use slimllm_audio::traits::SpeechEngine;
use slimllm_core::paths::AppPaths;

use super::{AudioBackend, Shared};
use crate::audio_state::AudioOperationReport;
use crate::backend::ReplySender;

impl From<&slimllm_audio::lease::GiveBackReport> for AudioOperationReport {
    fn from(report: &slimllm_audio::lease::GiveBackReport) -> Self {
        Self {
            previous_models: report.previous_models.clone(),
            vram_after_mb: report.vram_after_mb,
        }
    }
}

pub(super) struct OperationParts {
    pub(super) shared: Arc<Mutex<Shared>>,
    pub(super) host: Arc<dyn EngineHost>,
    pub(super) probe: Arc<dyn GpuProbe>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) paths: AppPaths,
    pub(super) tx: ReplySender,
}

impl AudioBackend {
    pub(super) fn parts(&self) -> OperationParts {
        OperationParts {
            shared: Arc::clone(&self.shared),
            host: Arc::clone(&self.host),
            probe: Arc::clone(&self.probe),
            clock: Arc::clone(&self.clock),
            paths: self.paths.clone(),
            tx: self.tx.clone(),
        }
    }
}

pub(super) async fn give_back(
    taken: TakenGpu,
    host: &Arc<dyn EngineHost>,
    probe: &Arc<dyn GpuProbe>,
    clock: &Arc<dyn Clock>,
    paths: &AppPaths,
) -> Result<AudioOperationReport, slimllm_audio::AudioError> {
    let report =
        gpu::give_back(taken, host.as_ref(), probe.as_ref(), clock.as_ref(), paths).await?;
    Ok(AudioOperationReport::from(&report))
}

pub(super) fn take_loaded(
    shared: &Arc<Mutex<Shared>>,
) -> (Option<Box<dyn SpeechEngine>>, Option<TakenGpu>) {
    match shared.lock() {
        Ok(mut shared) => (shared.engine.take(), shared.taken.take()),
        Err(_) => (None, None),
    }
}

#[cfg(test)]
#[path = "audio_backend_parts_tests.rs"]
mod tests;
