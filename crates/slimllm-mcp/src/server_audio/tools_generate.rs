//! Audio MCP tools: generation, conversion and direct speech.

use super::*;

#[tool_router(router = audio_generate_router, vis = "pub(super)")]
impl SlimServer {
    #[tool(
        description = "Start background Audio synthesis for all unfinished lines, or selected line IDs. The first ready model is used unless model is supplied. Optionally choose cpu or gpu for this job; GPU generation takes the lease, unloading Chat models and pausing Chat/API requests. audio_status reports progress, and the lease is automatically returned when work ends. Ask the user before generating speech or taking the GPU.",
        annotations(
            title = "Generate Audio",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_generate(
        &self,
        Parameters(params): Parameters<AudioGenerateParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let job = match params.line_ids {
            Some(ids) => Job::GenerateSelected(ids),
            None => Job::GenerateAll,
        };
        match runtime
            .start_generation(
                &self.ctx.config,
                &self.ctx.paths,
                params.model,
                params.device.map(Device::from),
                job,
            )
            .await
        {
            Ok(status) => tool_success(
                "Audio generation started in the background. Use audio_status to follow progress; pause, continue or stop with the matching Audio tool.",
                status,
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Regenerate every line in the open Audio book, including lines already marked done. Existing completed lines become stale first; generation runs in the background and audio_status reports progress. Optionally choose cpu or gpu; GPU generation takes the shared GPU lease. Ask the user before replacing generated speech or taking the GPU.",
        annotations(
            title = "Regenerate all Audio",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_regenerate_all(
        &self,
        Parameters(params): Parameters<AudioRegenerateAllParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .regenerate_all(
                &self.ctx.config,
                &self.ctx.paths,
                params.model,
                params.device.map(Device::from),
            )
            .await
        {
            Ok(status) => tool_success(
                "Audio regeneration for all lines started. Use audio_status to follow progress.",
                status,
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Convert a PyTorch .pt/.pth/.bin/.ckpt file or scan a folder for supported model files. Converted copies go under [audio] models_dir/converted; originals are never modified. The Rust pickle reader handles tensors without executing Python code. This may consume substantial CPU and memory; conversion continues in the background if the MCP caller disconnects, and audio_status reports its state. Ask the user before reading model files and writing converted copies.",
        annotations(
            title = "Convert Audio models",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_convert_models(
        &self,
        Parameters(params): Parameters<AudioConvertParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .convert_models(&self.ctx.config, &self.ctx.paths, params.path)
            .await
        {
            Ok(result) if result["failed"].as_u64().unwrap_or_default() > 0 => {
                let failed = result["failed"].as_u64().unwrap_or_default();
                let mut response = tool_error(format!(
                    "{failed} Audio model file(s) could not be converted."
                ));
                response.structured_content = Some(result);
                response
            }
            Ok(result) => tool_success("Audio model conversion finished.", result),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Speak one text string to a WAV file, without changing the open book. Needs exactly one of `voice` (a preset voice such as Kokoro's af_heart), `clip` (copy a voice from a WAV) or `prompt`. The default is the first ready Audio model and the configured cpu/gpu device; GPU synthesis takes the shared GPU lease. Runs in the background: audio_status with wait_seconds waits until the WAV is written; audio_stop cancels. Ask the user before reading a clip or prompt, taking the GPU, or writing the output; set overwrite=true only after approval to replace an existing file.",
        annotations(
            title = "Speak text to WAV",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_say(&self, Parameters(params): Parameters<AudioSayParams>) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .start_say(&self.ctx.config, &self.ctx.paths, params)
            .await
        {
            Ok(status) => tool_success(
                "Direct Audio speech started. Use audio_status to follow it or audio_stop to cancel.",
                status,
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Release a GPU lease left behind by another Audio program, such as a crashed or stuck Audio window (same as `slimllm audio release`). A crashed owner's lease is cleared and the Chat engine restarted if Audio had stopped it. A still-running owner is refused unless force=true; ask the user before forcing. Work started through this server is stopped with audio_stop instead.",
        annotations(
            title = "Release Audio GPU lease",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_release_lease(
        &self,
        Parameters(params): Parameters<AudioReleaseParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .release_lease(&self.ctx.paths, params.force.unwrap_or(false))
            .await
        {
            Ok(value) => tool_data(value),
            Err(error) => tool_error(error),
        }
    }
}
