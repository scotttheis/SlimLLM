//! Images tools that make pictures: create, edit, retry, status, stop, release.

use std::path::PathBuf;
use std::time::Duration;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};
use serde_json::{Value, json};
use slimllm_core::chat::ChatClient;
use slimllm_core::engine::handoff::{self, ReleaseOutcome, SlimHost};
use slimllm_core::engine::lease::{self, LeaseCheck, Owner};
use slimllm_image::ops_types::{SendRequest, State};
use slimllm_image::size::check_given;

use super::params::{
    ImageCreateParams, ImageEditParams, ImagePromptParams, ImageReleaseParams, ImageRetryParams,
    ImageStatusParams,
};
use super::util::{error_text, started_json, status_json};
use crate::picture::write_prompt;
use crate::server::SlimServer;
use crate::server_params::ChatParams;

const UNAVAILABLE: &str = "Image tools are unavailable: Images is switched off or could not start.";
const MAX_PICTURES: usize = 3;

fn data(value: Value) -> CallToolResult {
    CallToolResult::structured(value)
}

fn fail(text: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text.to_string())])
}

impl SlimServer {
    /// Picture files named by the caller: absolute, existing files that are not SlimLLM's own
    /// secret files (the rule the Audio path parameters follow).
    fn picture_paths(&self, pictures: Vec<String>) -> Result<Vec<PathBuf>, String> {
        if pictures.len() > MAX_PICTURES {
            return Err(format!("Give at most {MAX_PICTURES} pictures."));
        }
        let secrets = slimllm_core::secret::SecretFiles::new(
            self.ctx.paths.data_dir(),
            self.ctx.config_path.as_deref(),
        );
        pictures
            .into_iter()
            .map(|text| {
                let path = PathBuf::from(&text);
                if !path.is_absolute() || !path.is_file() {
                    return Err(format!(
                        "'{text}' is not an existing picture file (give the full path)."
                    ));
                }
                secrets.refuse(&path)?;
                Ok(path)
            })
            .collect()
    }
}

#[tool_router(router = images_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Have a local chat model turn a request into a detailed picture prompt. Returns `prompt`. It only writes a prompt and draws nothing: show the prompt to the person, and to draw it call image_create after they agree. If the model cannot answer, `prompt` is the request unchanged. Loading a model can take a minute.",
        annotations(
            title = "Write picture prompt",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn image_prompt(
        &self,
        Parameters(params): Parameters<ImagePromptParams>,
    ) -> CallToolResult {
        let request = params.request;
        if request.trim().is_empty() {
            return fail("Say what the picture should show.");
        }
        // The model is picked as the `chat` tool picks it.
        let chat = ChatParams {
            prompt: Some(request.clone()),
            messages: None,
            model: params.model,
            system: None,
            max_tokens: None,
            temperature: None,
        };
        let model = self.chat_request(chat).await.ok().and_then(|r| r.model);
        let prompt = match (model, ChatClient::new(&self.ctx.client)) {
            (Some(model), Ok(client)) => write_prompt(&client, &model, &request).await,
            _ => request,
        };
        data(json!({ "prompt": prompt }))
    }

    #[tool(
        description = "Make a picture from a text description. Without `conversation` it starts a new chat that remembers nothing. With `conversation` it continues that chat: the latest finished picture is changed by the new prompt, so the result builds on it (that one picture carries the memory; repeat in the prompt anything that is not visible in it); add `fresh: true` to ignore that memory. Returns at once with the conversation and turn IDs. Takes the graphics card from Chat until done, then give it back; follow with image_status wait_seconds (e.g. 300) to wait for the result. Ask the person before starting.",
        annotations(
            title = "Create picture",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn image_create(
        &self,
        Parameters(params): Parameters<ImageCreateParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let size = match check_given(params.width, params.height) {
            Ok(size) => size,
            Err(error) => return fail(error_text(error)),
        };
        let request = SendRequest {
            conversation: params.conversation,
            prompt: params.prompt,
            attach: vec![],
            base: None,
            size,
            fresh: params.fresh.unwrap_or(false),
        };
        match runtime.images().send(request).await {
            Ok(started) => data(started_json(&started)),
            Err(error) => fail(error_text(error)),
        }
    }

    #[tool(
        description = "Change a picture, or make one from pictures you give. Give `conversation` (and optionally `turn`; default the latest result) to edit what was made, and/or `pictures` (full paths of up to 3 files) to start from. Returns at once. Takes the graphics card from Chat until done; follow with image_status wait_seconds (e.g. 300). Ask the person before starting, and before reading a picture file given in `pictures`.",
        annotations(
            title = "Edit picture",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn image_edit(&self, Parameters(params): Parameters<ImageEditParams>) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let pictures = params.pictures.unwrap_or_default();
        if params.conversation.is_none() && pictures.is_empty() {
            return fail("Give a conversation or at least one picture to edit.");
        }
        let attach = match self.picture_paths(pictures) {
            Ok(paths) => paths,
            Err(error) => return fail(error),
        };
        let size = match check_given(params.width, params.height) {
            Ok(size) => size,
            Err(error) => return fail(error_text(error)),
        };
        let request = SendRequest {
            conversation: params.conversation,
            prompt: params.prompt,
            attach,
            base: params.turn,
            size,
            fresh: false,
        };
        match runtime.images().send(request).await {
            Ok(started) => data(started_json(&started)),
            Err(error) => fail(error_text(error)),
        }
    }

    #[tool(
        description = "Make a turn again with the same words and a new random seed. DELETES the old picture (and its Output folder copy) first; the result takes its place as a new turn. Returns at once. Takes the graphics card from Chat until done; follow with image_status wait_seconds (e.g. 300). Ask the person before starting.",
        annotations(
            title = "Retry picture",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_retry(
        &self,
        Parameters(params): Parameters<ImageRetryParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        match runtime
            .images()
            .retry(&params.conversation, &params.turn)
            .await
        {
            Ok(started) => data(started_json(&started)),
            Err(error) => fail(error_text(error)),
        }
    }

    #[tool(
        description = "Show what the picture maker is doing (state, phase, percent, the last result, whether the model, engine and CUDA libraries are installed). `plan` and `memory` show how the running engine was set up and the graphics/RAM reading it was based on. To wait for a picture to finish, give wait_seconds (at most 600, e.g. 300) instead of calling this again and again.",
        annotations(
            title = "Picture status",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_status(
        &self,
        Parameters(params): Parameters<ImageStatusParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let images = runtime.images();
        let wait = Duration::from_secs(params.wait_seconds.unwrap_or(0).min(600));
        if !wait.is_zero() {
            let mut rx = images.subscribe();
            let _ = tokio::time::timeout(wait, rx.wait_for(|s| s.state == State::Idle)).await;
        }
        data(status_json(
            &images.status(),
            images.ready(),
            images.loaded_elsewhere(),
        ))
    }

    #[tool(
        description = "Stop the picture being made. The turn ends as stopped. Returns stopped: true when something was running.",
        annotations(
            title = "Stop picture",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_stop(&self) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let images = runtime.images();
        let running = images.status().state == State::Working;
        if running {
            images.stop();
        }
        data(json!({ "stopped": running }))
    }

    #[tool(
        description = "Load the picture model ahead of time, so the next picture starts sooner; returns when it is in the graphics card (can take a minute). It takes the card from Chat as making a picture does, and keeps it until image_release. Refused while Audio or another SlimLLM program holds the card. Ask the person before starting.",
        annotations(
            title = "Load picture model",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_load(&self) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        match runtime.images().load().await {
            Ok(()) => data(json!({"loaded": true, "message": "Loaded the picture model."})),
            Err(error) => fail(error_text(error)),
        }
    }

    #[tool(
        description = "Release the graphics card held by Images and give it back to Chat (same as `slimllm image release`). Without force, ends this server's own idle picture engine. With force=true, also clears a lease held by another still-running Images program (stuck window); ask the person before forcing. Work in progress is stopped with image_stop first.",
        annotations(
            title = "Release Images GPU lease",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_release(
        &self,
        Parameters(params): Parameters<ImageReleaseParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let force = params.force.unwrap_or(false);
        let own = match lease::check_lease(&self.ctx.paths) {
            LeaseCheck::Free => true,
            LeaseCheck::Held(held) => {
                held.pid == std::process::id()
                    && Owner::from_str(&held.owner) == Some(Owner::Images)
            }
            LeaseCheck::Stale(_) => false,
            LeaseCheck::Unavailable => false,
        };
        // Our own engine is always stopped by its worker, forced or not.
        if own {
            return match runtime.images().release().await {
                Ok(()) => data(json!({"released": true, "message": "Released the GPU lease."})),
                Err(error) => fail(error_text(error)),
            };
        }
        let Ok(exe) = std::env::current_exe() else {
            return fail("Cannot find the SlimLLM program to restart the Chat engine.");
        };
        let host = SlimHost {
            config: self.ctx.config.clone(),
            config_path: self.ctx.config_path.clone(),
            paths: self.ctx.paths.clone(),
            exe,
        };
        match handoff::release(&host, &self.ctx.paths, Owner::Images, force).await {
            Err(error) => fail(error),
            Ok(ReleaseOutcome::NotHeld) => {
                data(json!({"released": false, "message": "Images does not hold the GPU."}))
            }
            Ok(ReleaseOutcome::OwnerRunning(held)) => fail(format!(
                "Images (pid {}, model {}) is still running. Stop it in its window; if it is stuck, ask the person before calling again with force=true.",
                held.pid, held.model
            )),
            Ok(ReleaseOutcome::HeldByOther(held)) => {
                let command = Owner::from_str(&held.owner)
                    .map_or("the other tool's release command", Owner::release_command);
                fail(format!(
                    "The graphics card is held by {}. Release it with `{command}`.",
                    held.owner_name()
                ))
            }
            Ok(ReleaseOutcome::Released {
                lease,
                engine_restarted,
            }) => data(json!({
                "released": true,
                "model": lease.model,
                "engine_restarted": engine_restarted,
                "message": if engine_restarted {
                    "Released the GPU lease and started the Chat engine again. Reload Chat model(s) if needed."
                } else {
                    "Released the GPU lease."
                },
            })),
        }
    }
}
