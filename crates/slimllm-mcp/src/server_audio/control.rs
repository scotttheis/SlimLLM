//! Audio MCP runtime: live stream, regenerate-all, job cleanup and pause/continue/stop.

use super::*;

impl AudioRuntime {
    pub(crate) async fn start_live_stream(
        &self,
        config: &Config,
        paths: &AppPaths,
        from: Option<String>,
        model_id: Option<String>,
        device: Option<Device>,
    ) -> Result<Value, String> {
        let from = match from {
            Some(from) => from,
            None => {
                let state = self.state.lock().await;
                let session = state
                    .session
                    .as_ref()
                    .ok_or_else(|| "Open or create an Audio book first.".to_owned())?;
                session
                    .lock()
                    .map_err(|_| "The Audio book is locked.".to_owned())?
                    .book()
                    .lines
                    .first()
                    .map(|line| line.id.clone())
                    .ok_or_else(|| "The open Audio book has no lines.".to_owned())?
            }
        };
        self.start_generation(config, paths, model_id, device, Job::LiveStream { from })
            .await
    }

    pub(crate) async fn regenerate_all(
        &self,
        config: &Config,
        paths: &AppPaths,
        model_id: Option<String>,
        device: Option<Device>,
    ) -> Result<Value, String> {
        self.finish_terminal(paths).await;
        let marked_stale = {
            let state = self.state.lock().await;
            ensure_book_can_change(&state)?;
            let session = state
                .session
                .as_ref()
                .ok_or_else(|| "Open or create an Audio book first.".to_owned())?;
            session
                .lock()
                .map_err(|_| "The Audio book is locked.".to_owned())?
                .mark_all_stale()
                .map_err(|error| error.to_string())?
        };
        let mut status = self
            .start_generation(config, paths, model_id, device, Job::GenerateAll)
            .await?;
        status["previously_done_marked_stale"] = json!(marked_stale);
        Ok(status)
    }

    pub(super) async fn clear_starting(&self) {
        self.state.lock().await.starting = false;
    }

    pub(super) async fn watch_generation(self, paths: AppPaths) {
        loop {
            tokio::time::sleep(Duration::from_millis(150)).await;
            if !self.finish_terminal(&paths).await {
                break;
            }
        }
    }

    pub(super) async fn finish_terminal(&self, paths: &AppPaths) -> bool {
        let cleanup = {
            let mut state = self.state.lock().await;
            state.refresh_worker();
            state.refresh_playback();
            let terminal = state.generation.active
                && !state.starting
                && state
                    .worker
                    .as_ref()
                    .is_some_and(|worker| !worker.is_busy());
            if terminal {
                state.generation.active = false;
                state.starting = true;
                Some((state.worker.take(), state.taken_gpu.take()))
            } else {
                None
            }
        };
        if let Some((worker, taken)) = cleanup {
            if let Some(worker) = worker {
                match tokio::task::spawn_blocking(move || worker.shutdown_and_take_engine()).await {
                    Ok(engine) => drop(engine),
                    Err(error) => tracing::error!(%error, "Audio worker shutdown task failed"),
                }
            }
            if let Some(taken) = taken {
                match self.give_back(taken, paths).await {
                    Ok(message) => self.state.lock().await.last_gpu_message = Some(message),
                    Err(error) => {
                        self.state.lock().await.last_gpu_message =
                            Some(format!("GPU lease release failed: {error}"));
                    }
                }
            }
            self.state.lock().await.starting = false;
        }
        self.state.lock().await.generation.active
    }

    pub(super) async fn give_back(
        &self,
        taken: TakenGpu,
        paths: &AppPaths,
    ) -> Result<String, String> {
        let report = gpu::give_back(
            taken,
            self.options.host.as_ref(),
            self.options.probe.as_ref(),
            self.options.clock.as_ref(),
            paths,
        )
        .await
        .map_err(|error| error.to_string())?;
        let message = if report.engine_restarted {
            format!(
                "Audio returned the GPU lease and restarted the Chat engine. Reload Chat model(s) if needed: {}.",
                if report.previous_models.is_empty() {
                    "none were loaded".into()
                } else {
                    report.previous_models.join(", ")
                }
            )
        } else {
            "Audio returned the GPU lease; the Chat engine was not running before Audio started."
                .into()
        };
        Ok(message)
    }

    pub(crate) async fn pause(&self) -> Result<bool, String> {
        self.command_worker(WorkerCmd::Pause).await
    }

    pub(crate) async fn continue_generation(&self) -> Result<bool, String> {
        self.command_worker(WorkerCmd::Continue).await
    }

    pub(crate) async fn stop(&self) -> Result<bool, String> {
        let say = {
            let state = self.state.lock().await;
            state.say_task.as_ref().and_then(|task| {
                let progress = task.progress.lock().ok()?;
                progress
                    .active
                    .then(|| (task.cancel.clone(), progress.device == "gpu"))
            })
        };
        if let Some((cancel, gpu_lease)) = say {
            cancel.cancel();
            return Ok(gpu_lease);
        }
        let gpu_lease = self.command_worker(WorkerCmd::Stop).await?;
        let mut state = self.state.lock().await;
        if state.playback.mode.as_deref() == Some("live") {
            if let Some(player) = state.live_player.as_ref() {
                player.stop();
            }
            state.playback.active = false;
            state.playback.paused = false;
            state.playback.state = "stopped".into();
            state.playback.current_line_id = None;
        }
        Ok(gpu_lease)
    }

    pub(super) async fn command_worker(&self, command: WorkerCmd) -> Result<bool, String> {
        let state = self.state.lock().await;
        let worker = state
            .worker
            .as_ref()
            .ok_or_else(|| "Audio generation is not active.".to_owned())?;
        if !worker.is_busy() {
            return Err("Audio generation is already finished.".into());
        }
        if matches!(command, WorkerCmd::Continue) && state.generation.state != "paused" {
            return Err("Audio generation is not paused.".into());
        }
        worker
            .send(command)
            .map_err(|error| format!("Could not control Audio generation: {error}"))?;
        Ok(state.taken_gpu.is_some())
    }

    /// Releases a GPU lease left behind by another Audio program (the MCP form of
    /// `slimllm audio release`). Work started by this server must be stopped with
    /// `audio_stop` instead, so its lease is returned in order.
    pub(crate) async fn release_lease(
        &self,
        paths: &AppPaths,
        force: bool,
    ) -> Result<Value, String> {
        {
            let mut state = self.state.lock().await;
            state.refresh_worker();
            if state.starting || state.taken_gpu.is_some() || say_is_active(&state) {
                return Err(
                    "This server's own Audio work holds the GPU; use audio_stop and the lease is returned when it ends."
                        .into(),
                );
            }
        }
        let outcome = gpu::release_from_cli(self.options.host.as_ref(), paths, force)
            .await
            .map_err(|error| error.to_string())?;
        Ok(match outcome {
            gpu::ReleaseOutcome::NotHeld => {
                json!({"released": false, "message": "Audio does not hold the GPU."})
            }
            gpu::ReleaseOutcome::OwnerRunning(held) => {
                return Err(format!(
                    "Audio (pid {}, model {}) is still running. Unload the model in its window; if it is stuck, ask the user before calling again with force=true.",
                    held.pid, held.model
                ));
            }
            gpu::ReleaseOutcome::HeldByOther(held) => {
                let command = slimllm_core::engine::lease::Owner::from_str(&held.owner)
                    .map_or("the other tool's release command", |owner| {
                        owner.release_command()
                    });
                return Err(format!(
                    "The graphics card is held by {}. Release it with `{command}` (the Images tool: image_release).",
                    held.owner_name()
                ));
            }
            gpu::ReleaseOutcome::Released {
                lease,
                engine_restarted,
            } => json!({
                "released": true,
                "model": lease.model,
                "engine_restarted": engine_restarted,
                "message": if engine_restarted {
                    "Released the GPU lease and started the Chat engine again. Reload Chat model(s) if needed."
                } else {
                    "Released the GPU lease."
                }
            }),
        })
    }
}
