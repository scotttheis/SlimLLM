//! Audio MCP tools: playback, generation control, export and status.

use super::*;

#[tool_router(router = audio_transport_router, vis = "pub(super)")]
impl SlimServer {
    #[tool(
        description = "Play completed lines from the open Audio book. Omit line_ids to play from the start, or provide selected completed line IDs in book order. Audio is sent to this computer's default output device; ask the user before starting playback.",
        annotations(
            title = "Play Audio book",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_play(
        &self,
        Parameters(params): Parameters<AudioPlaybackParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.play(params.line_ids).await {
            Ok(status) => tool_success(
                "Audio playback started. Use audio_status to follow it.",
                status,
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Synthesize and play live Audio from a line through the end of the open book. The default start is the first line; the Audio model and cpu/gpu device follow the normal Audio settings unless overridden. GPU synthesis takes the shared GPU lease. This plays speech on the default output device; ask the user before starting it.",
        annotations(
            title = "Live stream Audio",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_live_stream(
        &self,
        Parameters(params): Parameters<AudioLiveStreamParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .start_live_stream(
                &self.ctx.config,
                &self.ctx.paths,
                params.from,
                params.model,
                params.device.map(Device::from),
            )
            .await
        {
            Ok(status) => tool_success(
                "Audio live stream started. Use audio_status to follow generation and playback; audio_playback_stop stops both.",
                status,
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Pause Audio file playback or the live audio output without pausing book synthesis. Use audio_pause to pause synthesis itself.",
        annotations(
            title = "Pause Audio playback",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_playback_pause(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.pause_playback().await {
            Ok(()) => tool_success("Audio playback paused.", json!({"paused": true})),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Resume paused Audio file playback or live audio output.",
        annotations(
            title = "Resume Audio playback",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_playback_resume(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.resume_playback().await {
            Ok(()) => tool_success("Audio playback resumed.", json!({"resumed": true})),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Stop Audio file playback, or stop both the live stream and its synthesis job. The GPU lease held by live synthesis is returned when its worker shuts down.",
        annotations(
            title = "Stop Audio playback",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_playback_stop(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.stop_playback().await {
            Ok(()) => tool_success("Audio playback stopped.", json!({"stopped": true})),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Pause active Audio generation after its current line. The GPU lease stays held while paused; Chat and API clients remain paused until generation completes or is stopped.",
        annotations(
            title = "Pause Audio generation",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_pause(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.pause().await {
            Ok(gpu_lease) => tool_success(
                if gpu_lease {
                    "Audio pause requested; the current line will finish. Audio holds the GPU lease while paused, so Chat and API clients remain paused until generation completes or is stopped."
                } else {
                    "Audio pause requested; the current line will finish. Audio is using the CPU, so the shared GPU remains available to Chat."
                },
                json!({"pause_requested": true, "gpu_lease_remains_held": gpu_lease}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Continue a paused Audio generation job. If Audio owns the GPU, Chat and API clients remain paused until the job completes or is stopped; audio_status shows progress.",
        annotations(
            title = "Continue Audio generation",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_continue(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.continue_generation().await {
            Ok(gpu_lease) => tool_success(
                if gpu_lease {
                    "Audio generation continued. The GPU lease remains held until the job completes or is stopped; Chat and API clients are still paused."
                } else {
                    "Audio generation continued on the CPU; the shared GPU remains available to Chat."
                },
                json!({"continued": true, "gpu_lease_remains_held": gpu_lease}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Regenerate one line in the open Audio book, even if it is already done. The job runs in the background; check audio_status. Optionally choose cpu or gpu; GPU generation takes the shared GPU lease, pausing Chat and API clients until the job stops or completes.",
        annotations(
            title = "Regenerate Audio line",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_regenerate_line(
        &self,
        Parameters(params): Parameters<AudioRegenParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .start_generation(
                &self.ctx.config,
                &self.ctx.paths,
                params.model,
                params.device.map(Device::from),
                Job::Regen(params.line_id),
            )
            .await
        {
            Ok(status) => tool_success("Audio regeneration started in the background.", status),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Stop active Audio generation or direct text-to-WAV synthesis. The current speech task is cancelled; any GPU lease is returned when its worker exits. Use audio_status to confirm.",
        annotations(
            title = "Stop Audio generation",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_stop(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.stop().await {
            Ok(gpu_lease) => tool_success(
                if gpu_lease {
                    "Audio stop requested. The model will unload and the GPU lease will be returned after the worker stops."
                } else {
                    "Audio stop requested. The CPU worker will stop; Chat keeps the GPU."
                },
                json!({"stop_requested": true, "gpu_lease_will_be_returned": gpu_lease}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Start exporting done lines of the open Audio book to MP3 or M4B. Set overwrite=true only after the user approves replacing the destination. Export runs in the background; audio_status shows progress and audio_cancel_export cancels it. ffmpeg starts hidden.",
        annotations(
            title = "Export Audio book",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_export(
        &self,
        Parameters(params): Parameters<AudioExportParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .start_export(
                &self.ctx.config,
                params.output,
                params.format,
                params.overwrite.unwrap_or(false),
            )
            .await
        {
            Ok(status) => tool_success(
                "Audio export started. Use audio_status for progress or audio_cancel_export to cancel.",
                status,
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Cancel the active Audio export. The temporary output is discarded and any previous destination is preserved.",
        annotations(
            title = "Cancel Audio export",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_cancel_export(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.cancel_export().await {
            Ok(()) => tool_success(
                "Audio export cancellation requested.",
                json!({"cancel_requested": true}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Show Audio book line counts, generation, direct WAV speech, playback and export progress, ready model, the current shared GPU lease and the GPU memory this server process holds (process_vram_mb: its loaded Audio models). To wait for audio_generate, audio_say or audio_export to finish, give wait_seconds (e.g. 300) instead of calling this again and again. When Audio owns the GPU, Chat and API clients are paused; completion returns the lease automatically.",
        annotations(title = "Audio status", read_only_hint = true, open_world_hint = false)
    )]
    async fn audio_status(
        &self,
        Parameters(params): Parameters<AudioStatusParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let wait = Duration::from_secs(params.wait_seconds.unwrap_or(0).min(600));
        let start = std::time::Instant::now();
        loop {
            let status = runtime.status(&self.ctx.config, &self.ctx.paths).await;
            if start.elapsed() >= wait || !audio_busy(&status) {
                return tool_data(status);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

/// Generation, direct speech or an export is still running, or a job is loading its model or
/// giving the GPU back (what `wait_seconds` waits for).
fn audio_busy(status: &Value) -> bool {
    status["generation"]["active"] == true
        || status["starting_or_finishing"] == true
        || status["say"]["running"] == true
        || status["export"]["running"] == true
}
