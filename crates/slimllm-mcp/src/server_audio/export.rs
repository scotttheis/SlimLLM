//! Audio MCP runtime: status reporting and export.

use super::*;

impl AudioRuntime {
    pub(crate) async fn status(&self, config: &Config, paths: &AppPaths) -> Value {
        self.finish_terminal(paths).await;
        // GPU memory this server process holds: the Audio models it loaded (read before the
        // state lock, since reading takes a moment).
        let process_vram_mb = tokio::task::spawn_blocking(|| {
            slimllm_core::gpu_memory::GpuMemory::read()
                .map(|gpu| gpu.process_mb(std::process::id()))
        })
        .await
        .ok()
        .flatten();
        let mut state = self.state.lock().await;
        state.refresh_worker();
        state.refresh_playback();
        state.refresh_export();
        let book = state.session.as_ref().and_then(|session| {
            session
                .lock()
                .ok()
                .map(|session| book_status(session.book()))
        });
        let export = state.export.as_ref().map(|task| {
            let progress = task.progress.lock().ok().and_then(|value| *value);
            json!({
                "running": task.thread.as_ref().is_some_and(|thread| !thread.is_finished()),
                "output": task.output,
                "progress": progress.map(|value| json!({"lines_done": value.lines_done, "lines_total": value.lines_total, "fraction": value.fraction})),
            })
        });
        let say = state.say_task.as_ref().and_then(|task| {
            task.progress.lock().ok().map(|progress| {
                json!({
                    "running": progress.active,
                    "state": progress.state,
                    "output": progress.output,
                    "model": progress.model,
                    "device": progress.device,
                    "error": progress.error,
                    "message": progress.message,
                })
            })
        });
        let queued_ahead = if state.playback.mode.as_deref() == Some("live") {
            state.live_player.as_ref().map(LivePlayer::queued_ahead)
        } else {
            None
        };
        let playback = json!({
            "active": state.playback.active,
            "paused": state.playback.paused,
            "mode": state.playback.mode,
            "state": state.playback.state,
            "current_line_id": state.playback.current_line_id,
            "done": state.playback.done,
            "total": state.playback.total,
            "queued_ahead": queued_ahead,
            "error": state.playback.error,
        });
        let held = slimllm_core::engine::lease::read_lease(paths);
        json!({
            "enabled": config.audio.enabled,
            "book": book,
            "generation": {
                "active": state.generation.active,
                "state": state.generation.state,
                "model": state.generation.model,
                "device": state.generation.device,
                "done": state.generation.done,
                "total": state.generation.total,
                "failed": state.generation.failed,
                "error": state.generation.error,
            },
            "playback": playback,
            "say": say,
            "export": export,
            "last_export": state.last_export,
            "gpu_lease": held.map(|lease| json!({"owner": lease.owner, "owner_name": lease.owner_name(), "model": lease.model, "pid": lease.pid, "held_by_this_process": lease.pid == std::process::id()})),
            "gpu_message": state.last_gpu_message,
            "process_vram_mb": process_vram_mb,
            // A job is loading its model or giving the GPU back to Chat: not "active" yet or
            // any more, but exports, saves and edits wait for it (14.5).
            "starting_or_finishing": state.starting,
        })
    }

    pub(crate) async fn start_export(
        &self,
        config: &Config,
        output: PathBuf,
        format: Option<String>,
        overwrite: bool,
    ) -> Result<Value, String> {
        self.refresh_export().await;
        let mut state = self.state.lock().await;
        state.refresh_playback();
        if state.starting
            || state.worker.as_ref().is_some_and(WorkerHandle::is_busy)
            || say_is_active(&state)
        {
            return Err(busy_message(&state, "exporting"));
        }
        if state.export.is_some() {
            return Err("An Audio export is already running.".into());
        }
        if state.playback.active {
            return Err("Stop Audio playback before starting an export.".into());
        }
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        let session = session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?;
        let book = session.book().clone();
        let directory = session.working_dir().to_path_buf();
        drop(session);
        let format = export_format(&output, format.as_deref(), config.audio.export_format)?;
        validate_export_path(&output, &directory, overwrite)?;
        if let Some(parent) = output
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "Could not create export folder '{}': {error}",
                    parent.display()
                )
            })?;
        }
        let cancel = Cancel::new();
        let thread_cancel = cancel.clone();
        let progress = Arc::new(StdMutex::new(None));
        let thread_progress = Arc::clone(&progress);
        let result = Arc::new(StdMutex::new(None));
        let thread_result = Arc::clone(&result);
        let ffmpeg = config.audio.ffmpeg.clone();
        let thread_output = output.clone();
        let thread = std::thread::Builder::new()
            .name("slimllm-mcp-audio-export".into())
            .spawn(move || {
                let outcome = export_book(
                    &book,
                    &directory,
                    &thread_output,
                    format,
                    &ffmpeg,
                    &thread_cancel,
                    |update| {
                        if let Ok(mut progress) = thread_progress.lock() {
                            *progress = Some(update);
                        }
                    },
                );
                let message = match outcome {
                    Ok(ExportOutcome::Completed(report)) => format!(
                        "Exported {} ({:.1} seconds, {} lines skipped).",
                        report.output.display(),
                        report.duration_seconds,
                        report.lines_skipped
                    ),
                    Ok(ExportOutcome::Cancelled) => "Audio export cancelled.".into(),
                    Err(error) => format!("Audio export failed: {error}"),
                };
                if let Ok(mut result) = thread_result.lock() {
                    *result = Some(message);
                }
            })
            .map_err(|error| format!("Could not start the Audio export thread: {error}"))?;
        state.last_export = None;
        state.export = Some(ExportTask {
            cancel,
            output: output.clone(),
            progress,
            result,
            thread: Some(thread),
        });
        drop(state);
        let runtime = self.clone();
        tokio::spawn(async move { runtime.watch_export().await });
        Ok(
            json!({"started": true, "output": output, "format": format_name(format), "message": "Export started; call audio_status to check progress. The ffmpeg process runs hidden and can be cancelled with audio_cancel_export."}),
        )
    }

    pub(super) async fn watch_export(self) {
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            self.refresh_export().await;
            if self.state.lock().await.export.is_none() {
                break;
            }
        }
    }

    pub(super) async fn refresh_export(&self) {
        self.state.lock().await.refresh_export();
    }

    pub(crate) async fn cancel_export(&self) -> Result<(), String> {
        let state = self.state.lock().await;
        let task = state
            .export
            .as_ref()
            .ok_or_else(|| "No Audio export is running.".to_owned())?;
        task.cancel.cancel();
        Ok(())
    }
}
