//! Audio MCP tools: narrators and pauses.

use super::*;

#[tool_router(router = audio_narrators_router, vis = "pub(super)")]
impl SlimServer {
    #[tool(
        description = "Assign an existing narrator to every line, or to selected line IDs. Pass null to clear the assignment. Changing assignments can mark generated audio stale; ask the user before editing the book.",
        annotations(
            title = "Set Audio narrator",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_set_narrator(
        &self,
        Parameters(params): Parameters<AudioSetNarratorParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .set_narrator(&self.ctx.paths, params.narrator.as_deref(), params.line_ids)
            .await
        {
            Ok(changed) => tool_success(
                format!("Updated narrator assignment on {changed} line(s)."),
                json!({"changed": changed}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Add a named narrator that uses a preset voice from a ready Audio model. Ask the user before writing narrator settings. The model engine is stored with the narrator so generation can select a matching engine.",
        annotations(
            title = "Add Audio narrator",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_add_preset_narrator(
        &self,
        Parameters(params): Parameters<AudioNarratorParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .add_preset_narrator(
                &self.ctx.config,
                &self.ctx.paths,
                &params.name,
                &params.model,
                &params.voice,
            )
            .await
        {
            Ok(()) => tool_success(
                "Added the narrator preset.",
                json!({"name": params.name, "model": params.model, "voice": params.voice}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Add a narrator from a local WAV reference clip at least three seconds long; cloning models (VibeVoice, Qwen3-TTS Base, IndexTTS-2) speak in that voice; IndexTTS-2 uses the voice only, so clone_mode has no effect on it. A neighboring .reference.txt transcript is read when present; clone_mode chooses auto (default), xvector (voice only, for a clip whose text does not match) or icl (voice and words, needs the transcript). The selected ready model determines the narrator engine. Ask the user before reading local files or writing narrator settings.",
        annotations(
            title = "Add Audio clip narrator",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_add_clip_narrator(
        &self,
        Parameters(params): Parameters<AudioClipNarratorParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .add_clip_narrator(
                &self.ctx.config,
                &self.ctx.paths,
                &params.name,
                &params.model,
                &params.path,
                params.clone_mode.as_deref(),
            )
            .await
        {
            Ok(()) => tool_success(
                format!("Added narrator '{}' from the reference clip.", params.name),
                json!({"name": params.name, "model": params.model, "path": params.path}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Add a narrator from an existing converted .safetensors voice prompt. Raw pickle prompts are not accepted. The selected ready model determines the narrator engine. Ask the user before reading local files or writing narrator settings.",
        annotations(
            title = "Add Audio prompt narrator",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_add_prompt_narrator(
        &self,
        Parameters(params): Parameters<AudioNarratorFileParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .add_prompt_narrator(
                &self.ctx.config,
                &self.ctx.paths,
                &params.name,
                &params.model,
                &params.path,
            )
            .await
        {
            Ok(()) => tool_success(
                format!(
                    "Added narrator '{}' from the converted voice prompt.",
                    params.name
                ),
                json!({"name": params.name, "model": params.model, "path": params.path}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Update selected narrator settings. Omitted fields stay unchanged. Supply model and preset together to change its voice; clone_mode (auto, xvector, icl) changes how a clip narrator copies its clip; speed clamps to 0.5–2.0 and pitch to -12–12 semitones. Name changes update the open book; synthesis changes mark completed assigned lines stale. Ask the user before changing narrator settings.",
        annotations(
            title = "Update Audio narrator",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_update_narrator(
        &self,
        Parameters(params): Parameters<AudioUpdateNarratorParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .update_narrator(&self.ctx.config, &self.ctx.paths, params)
            .await
        {
            Ok(result) => tool_success("Updated Audio narrator settings.", result),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Delete a saved narrator and clear its assignments and recorded narrator references from the open Audio book working copy. Save the book to persist those book changes. Ask the user before deleting narrator settings.",
        annotations(
            title = "Delete Audio narrator",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_delete_narrator(
        &self,
        Parameters(params): Parameters<AudioNarratorNameParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.delete_narrator(&self.ctx.paths, &params.name).await {
            Ok(changed) => tool_success(
                format!(
                    "Deleted narrator '{}' and cleared it on {changed} line(s).",
                    params.name
                ),
                json!({"name": params.name, "cleared_lines": changed}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Set the pauses for the open Audio book. The line pause is used in MP3/M4B export; the sentence pause is inserted between synthesized parts of a long line. Values are milliseconds up to 60000. Ask the user before changing book settings.",
        annotations(
            title = "Set Audio pauses",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_set_pauses(
        &self,
        Parameters(params): Parameters<AudioSetPausesParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .set_pauses(
                &self.ctx.paths,
                params.pause_line_ms,
                params.pause_sentence_ms,
            )
            .await
        {
            Ok(settings) => tool_data(
                json!({"pause_line_ms": settings.pause_line_ms, "pause_sentence_ms": settings.pause_sentence_ms}),
            ),
            Err(error) => tool_error(error),
        }
    }
}
