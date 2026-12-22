//! Worker ownership, control routing and Audio backend lifecycle integration.

use std::time::{Duration, Instant};

use slimllm_audio::lease as gpu;
use slimllm_audio::traits::SpeechEngine;
use tokio::task::JoinHandle;

use super::AudioBackend;
use super::parts::{give_back, take_loaded};
use crate::audio_gen::AudioGenAction;
use crate::audio_state::{AudioOperationReport, AudioReply};
use crate::state::{GuiState, Reply};

const LEASE_POLL: Duration = Duration::from_secs(1);
/// The lease is also sent unchanged this often, so a stale value the window took from an
/// older reply is put right.
const LEASE_RESEND: Duration = Duration::from_secs(10);
/// On app close: the VRAM wait plus time to start Chat's engine again.
const CLOSE_GIVE_BACK: Duration = Duration::from_secs(gpu::VRAM_WAIT.as_secs() + 20);

impl AudioBackend {
    /// Starts the lease watch once. It reads the lease every second off the window thread
    /// and wakes the window only when the lease changed (or every `LEASE_RESEND`). Polling
    /// from the window instead redrew it about twice a second for as long as it was open.
    pub fn tick(&mut self) -> Option<Duration> {
        if self.config.enabled && self.lease_watch.is_none() {
            self.lease_watch = Some(self.rt.spawn(watch_lease(
                self.paths.clone(),
                self.tx.clone(),
                LEASE_POLL,
            )));
        }
        None
    }

    /// Polls worker, playback and export events on the UI frame and schedules repainting.
    pub(crate) fn tick_generation(&mut self, state: &mut GuiState) -> Option<Duration> {
        for reply in self.gen_backend.poll() {
            state.on_audio_reply(AudioReply::Generation(reply));
        }
        self.gen_backend.repaint_after()
    }

    pub(super) fn perform_generation(&mut self, state: &mut GuiState, action: AudioGenAction) {
        if !self.gen_backend.prepare(state, &action) {
            return;
        }
        let engine = if action.needs_worker()
            && !self.gen_backend.has_worker()
            && state.audio.loaded_model.is_some()
            && state.audio.book.session_handle().is_some()
        {
            self.shared
                .lock()
                .ok()
                .and_then(|mut shared| (!shared.closing).then(|| shared.engine.take()).flatten())
        } else {
            None
        };
        self.gen_backend.perform(state, action, engine);
    }

    pub(super) fn unload(&mut self, state: &mut GuiState) {
        if self.refuse_control_while_generating(state) {
            return;
        }
        let had_worker = self.gen_backend.has_worker();
        let generation_shutdown = self.gen_backend.shutdown_for_unload(&self.rt);
        let parts = self.parts();
        self.operation = Some(self.rt.spawn(async move {
            wait_for_generation(generation_shutdown).await;
            let (engine, taken) = take_loaded(&parts.shared);
            let was_loaded = had_worker || engine.is_some();
            if let Err(error) = drop_engine(engine).await {
                parts.tx.send(
                    0,
                    Reply::Audio(AudioReply::Unloaded {
                        result: Err(error),
                        lease: crate::audio_lease::read(&parts.paths),
                    }),
                );
                return;
            }
            let result = if let Some(taken) = taken {
                give_back(taken, &parts.host, &parts.probe, &parts.clock, &parts.paths)
                    .await
                    .map_err(|error| error.to_string())
            } else if was_loaded {
                Ok(AudioOperationReport::default())
            } else {
                Err("No Audio model is loaded in this window.".into())
            };
            let lease = crate::audio_lease::read(&parts.paths);
            parts
                .tx
                .send(0, Reply::Audio(AudioReply::Unloaded { result, lease }));
        }));
    }

    pub(super) fn release(&mut self, state: &mut GuiState) {
        if self.refuse_control_while_generating(state) {
            return;
        }
        let owned = state
            .audio
            .lease
            .as_ref()
            .is_some_and(|lease| lease.pid == std::process::id());
        let had_worker = self.gen_backend.has_worker();
        let previous_models = state.audio.previous_models.clone();
        let preserve_loaded_model = !owned && !had_worker && state.audio.loaded_model.is_some();
        let generation_shutdown = self.gen_backend.shutdown_for_unload(&self.rt);
        let parts = self.parts();
        self.operation = Some(self.rt.spawn(async move {
            wait_for_generation(generation_shutdown).await;
            let mut result = None;
            if owned {
                let (engine, taken) = take_loaded(&parts.shared);
                if let Err(error) = drop_engine(engine).await {
                    result = Some(Err(error));
                } else if let Some(taken) = taken {
                    result = Some(
                        give_back(taken, &parts.host, &parts.probe, &parts.clock, &parts.paths)
                            .await
                            .map_err(|error| error.to_string()),
                    );
                } else if had_worker {
                    result = Some(Ok(AudioOperationReport::default()));
                }
            }
            let report = if let Some(result) = result {
                result
            } else {
                match gpu::release_from_cli(parts.host.as_ref(), &parts.paths, false).await {
                    Ok(gpu::ReleaseOutcome::HeldByOther(lease)) => {
                        Err(held_by_other_text(&lease))
                    }
                    Ok(gpu::ReleaseOutcome::OwnerRunning(lease)) => Err(format!(
                        "Audio is still running in another process (pid {}, model {}). Unload it in its window first.",
                        lease.pid, lease.model
                    )),
                    Ok(gpu::ReleaseOutcome::Released { .. } | gpu::ReleaseOutcome::NotHeld) => {
                        Ok(AudioOperationReport {
                            previous_models,
                            vram_after_mb: parts.probe.used_mb(),
                        })
                    }
                    Err(error) => Err(error.to_string()),
                }
            };
            let lease = crate::audio_lease::read(&parts.paths);
            parts.tx.send(
                0,
                Reply::Audio(AudioReply::Released {
                    result: report,
                    lease,
                    preserve_loaded_model,
                }),
            );
        }));
    }

    fn refuse_control_while_generating(&self, state: &mut GuiState) -> bool {
        if state.audio.generating || self.gen_backend.worker_busy() {
            state.audio.error = Some("Stop generation first".into());
            state.audio.busy = false;
            state.audio.model_op = None;
            true
        } else {
            false
        }
    }

    /// Stops the generation worker before returning any GPU lease during window shutdown.
    /// Engine teardown stays on a blocking worker thread.
    pub fn shutdown(&mut self) {
        // eframe closes on its synchronous UI thread, outside Tokio. Timer futures
        // must be constructed with this runtime entered, before block_on polls them.
        let _runtime = self.rt.enter();
        let started = Instant::now();
        if let Some(watch) = self.lease_watch.take() {
            watch.abort();
        }
        if let Ok(mut shared) = self.shared.lock() {
            shared.closing = true;
        }
        if let Some(generation) = self.gen_backend.shutdown(&self.rt) {
            let left = gpu::VRAM_WAIT.saturating_sub(started.elapsed());
            if left.is_zero()
                || !matches!(
                    self.rt.block_on(tokio::time::timeout(left, generation)),
                    Ok(Ok(()))
                )
            {
                tracing::warn!("Audio generation shutdown did not finish before exit");
                return;
            }
        }
        if let Some(operation) = self.operation.take() {
            let left = gpu::VRAM_WAIT.saturating_sub(started.elapsed());
            if left.is_zero()
                || !matches!(
                    self.rt.block_on(tokio::time::timeout(left, operation)),
                    Ok(Ok(()))
                )
            {
                tracing::warn!("Audio operation did not finish before exit");
                return;
            }
        }
        let (engine, taken) = match self.shared.lock() {
            Ok(mut shared) => (shared.engine.take(), shared.taken.take()),
            Err(_) => (None, None),
        };
        if let Some(engine) = engine {
            let task = self.rt.spawn_blocking(move || drop(engine));
            let left = gpu::VRAM_WAIT.saturating_sub(started.elapsed());
            if left.is_zero()
                || !matches!(
                    self.rt.block_on(tokio::time::timeout(left, task)),
                    Ok(Ok(()))
                )
            {
                tracing::warn!("Audio model shutdown did not finish before exit");
                return;
            }
        }
        // Giving the GPU back has its own budget: its VRAM wait alone may take VRAM_WAIT, and
        // a share of an already spent budget would leave the lease behind and Chat's engine
        // stopped (AUDIO_PLAN §3.2: app close gives the GPU back).
        if let Some(taken) = taken {
            let result = self.rt.block_on(tokio::time::timeout(
                CLOSE_GIVE_BACK,
                give_back(taken, &self.host, &self.probe, &self.clock, &self.paths),
            ));
            match result {
                Err(error) => tracing::warn!("Audio GPU release on exit timed out: {error}"),
                Ok(Err(error)) => tracing::warn!("Audio GPU release on exit failed: {error}"),
                Ok(Ok(_)) => {}
            }
        } else if crate::audio_lease::read(&self.paths)
            .is_some_and(|lease| lease.pid == std::process::id())
        {
            let result = self.rt.block_on(tokio::time::timeout(
                CLOSE_GIVE_BACK,
                gpu::release_from_cli(self.host.as_ref(), &self.paths, false),
            ));
            match result {
                Err(error) => tracing::warn!("Audio GPU release on exit timed out: {error}"),
                Ok(Err(error)) => tracing::warn!("Audio GPU release on exit failed: {error}"),
                Ok(Ok(_)) => {}
            }
        }
    }
}

/// Reads the lease file every `every` and tells the window when it changed (another program,
/// such as `slimllm mcp`, can take or give back the GPU). Ends once the window is gone.
pub(super) async fn watch_lease(
    paths: slimllm_core::paths::AppPaths,
    tx: crate::backend::ReplySender,
    every: Duration,
) {
    let mut last = None;
    let mut sent_at = Instant::now();
    while !tx.is_closed() {
        let read_paths = paths.clone();
        if let Ok(lease) =
            tokio::task::spawn_blocking(move || crate::audio_lease::read(&read_paths)).await
            && (last.as_ref() != Some(&lease) || sent_at.elapsed() >= LEASE_RESEND)
        {
            if !tx.send(0, Reply::Audio(AudioReply::LeaseChecked(lease.clone()))) {
                return;
            }
            last = Some(lease);
            sent_at = Instant::now();
        }
        tokio::time::sleep(every).await;
    }
}

async fn wait_for_generation(task: Option<JoinHandle<()>>) {
    if let Some(task) = task
        && let Err(error) = task.await
    {
        tracing::warn!(%error, "Audio generation shutdown task failed");
    }
}

async fn drop_engine(engine: Option<Box<dyn SpeechEngine>>) -> Result<(), String> {
    if let Some(engine) = engine {
        tokio::task::spawn_blocking(move || drop(engine))
            .await
            .map_err(|error| format!("Audio model shutdown failed: {error}"))?;
    }
    Ok(())
}

/// What the status line says when another tool (not Audio) holds the GPU.
fn held_by_other_text(held: &slimllm_core::engine::lease::Lease) -> String {
    use slimllm_core::engine::lease::Owner;
    let mut text = format!(
        "The graphics card is held by {} (pid {}).",
        held.owner_name(),
        held.pid
    );
    if let Some(owner) = Owner::from_str(&held.owner) {
        text.push_str(&format!(" Release it with `{}`.", owner.release_command()));
    }
    text
}

#[cfg(test)]
#[path = "audio_backend_generation_tests.rs"]
mod tests;
