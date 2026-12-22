//! Taking the GPU from Chat and giving it back (the design notes §3.2). The steps live in
//! `slimllm_core::engine::handoff`, shared with Images; this module re-exports them and
//! fixes the owner to Audio, so Audio's callers keep their names and argument lists.

use slimllm_core::engine::handoff;
use slimllm_core::engine::lease::Owner;
use slimllm_core::paths::AppPaths;

pub use slimllm_core::engine::handoff::{
    BoxFut, Clock, EngineHost, GiveBackReport, GpuProbe, NvidiaSmi, ReleaseOutcome, SlimHost,
    TakenGpu, TokioClock, VRAM_POLL, VRAM_SLACK_MB, VRAM_WAIT, parse_used_mb,
};

use crate::error::Result;

/// Writes the Audio lease, then unloads every router model and stops the engine; see
/// [`handoff::take_gpu`]. The caller loads its engine on CUDA afterwards.
pub async fn take_gpu(
    host: &dyn EngineHost,
    probe: &dyn GpuProbe,
    paths: &AppPaths,
    model: &str,
) -> Result<TakenGpu> {
    Ok(handoff::take_gpu(host, probe, paths, Owner::Audio, model).await?)
}

/// Gives the GPU back once the caller has dropped its engine; see [`handoff::give_back`].
pub async fn give_back(
    taken: TakenGpu,
    host: &dyn EngineHost,
    probe: &dyn GpuProbe,
    clock: &dyn Clock,
    paths: &AppPaths,
) -> Result<GiveBackReport> {
    Ok(handoff::give_back(taken, host, probe, clock, paths).await?)
}

/// `slimllm audio release` from another process; see [`handoff::release`].
pub async fn release_from_cli(
    host: &dyn EngineHost,
    paths: &AppPaths,
    force: bool,
) -> Result<ReleaseOutcome> {
    Ok(handoff::release(host, paths, Owner::Audio, force).await?)
}

#[cfg(test)]
#[path = "lease_tests.rs"]
mod tests;
