//! The model list over MCP (task 18.10, Rule 17): every Chat, Audio, Voice and Image model with where it
//! is, finding models already on the PC, downloading one in the background, and the one Hugging
//! Face token. The work is `models_hub::Hub`, the same code as the app's lists and `slimllm models`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};
use slimllm_core::models::{Availability, Kind};

use crate::models_hub::GetError;
use crate::server::SlimServer;

/// How each finished download ended, by model id (the last one only).
pub(crate) type SharedResults = Arc<Mutex<HashMap<String, String>>>;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelsListParams {
    /// Only this kind: "chat", "audio", "voice" or "image". Default: all.
    pub kind: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelsScanParams {
    /// A folder to look in as well; it is remembered in the configuration.
    pub folder: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelIdParams {
    /// A model id from models_list.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelStatusParams {
    /// A model id from models_list. Default: every download that is running or waiting.
    pub id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct HfConnectParams {
    /// A Hugging Face "Read" access token. It is checked with Hugging Face, saved only if
    /// accepted, and never shown again.
    pub token: String,
}

impl std::fmt::Debug for HfConnectParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HfConnectParams { token: <hidden> }")
    }
}

fn error(message: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.to_string())])
}

fn success(message: impl Into<String>, value: Value) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(message)]);
    result.structured_content = Some(value);
    result
}

fn results(slot: &SharedResults) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Deletes the saved Hugging Face token. `hf_disconnect` and `audio_forget_token` both end here.
pub(crate) fn forget_token(data_dir: &std::path::Path) -> CallToolResult {
    match slimllm_core::hf::forget(data_dir) {
        Ok(existed) => success(
            if existed {
                "Token deleted."
            } else {
                "No token was saved."
            },
            json!({"deleted": existed}),
        ),
        Err(e) => error(e),
    }
}

fn parse_kind(text: &str) -> Option<Kind> {
    match text.to_ascii_lowercase().as_str() {
        "chat" => Some(Kind::Chat),
        "audio" => Some(Kind::Audio),
        "voice" => Some(Kind::Voice),
        "image" => Some(Kind::Image),
        _ => None,
    }
}

#[tool_router(router = models_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "List every model SlimLLM knows (Chat, Audio, Voice, Images) with its availability: ready (on this computer, also when found in another program's folder such as LM Studio), a download with its size, needs_sign_in or needs_terms (Hugging Face), downloading, or unavailable. The result includes `gpu_vram_mib` (null if it could not be read); each model includes `min_vram_mib` and whether it is `suggested` for this card, plus `place`. Ready first, then suggested. Never returns a token.",
        annotations(title = "List models", read_only_hint = true, open_world_hint = false)
    )]
    async fn models_list(
        &self,
        Parameters(params): Parameters<ModelsListParams>,
    ) -> CallToolResult {
        let kind = match params.kind.as_deref() {
            None => None,
            Some(text) => match parse_kind(text) {
                Some(kind) => Some(kind),
                None => {
                    return error(format!(
                        "Unknown kind '{text}'; use chat, audio, voice or image."
                    ));
                }
            },
        };
        let hub = Arc::clone(&self.hub);
        match tokio::task::spawn_blocking(move || hub.list_report(kind)).await {
            Ok(report) => success(
                format!("{} models.", report.models.len()),
                json!({
                    "gpu_vram_mib": report.gpu_vram_mib,
                    "models": report.models
                }),
            ),
            Err(e) => error(e),
        }
    }

    #[tool(
        description = "Look for models that are already on this computer (LM Studio, the Hugging Face cache, the models folders and any extra folder) and list them as ready; nothing is copied or moved. With `folder` that folder is added (and remembered) first.",
        annotations(
            title = "Look for models",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn models_scan(
        &self,
        Parameters(params): Parameters<ModelsScanParams>,
    ) -> CallToolResult {
        let folder = params.folder.map(PathBuf::from);
        if let Some(folder) = &folder
            && !folder.is_dir()
        {
            return error(format!("{} is not a folder.", folder.display()));
        }
        let hub = Arc::clone(&self.hub);
        match tokio::task::spawn_blocking(move || hub.rescan(folder)).await {
            Ok(Ok(counts)) => success(
                format!(
                    "Found {} catalog models and {} other chat models in other folders.",
                    counts.matched, counts.found_chat
                ),
                json!({"matched": counts.matched, "found_chat": counts.found_chat}),
            ),
            Ok(Err(e)) => error(e),
            Err(e) => error(e),
        }
    }

    #[tool(
        description = "Download a model that is not here yet, in the background (resumes after an interruption, checked by size and SHA-256, free space checked first). Returns at once; follow with models_get_status; stop with models_cancel. Ask the user first, naming the size from models_list. A gated model needs hf_connect first. After a finished Chat download call refresh_models, then load_model.",
        annotations(
            title = "Download a model",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn models_get(&self, Parameters(params): Parameters<ModelIdParams>) -> CallToolResult {
        let id = params.id;
        let hub = Arc::clone(&self.hub);
        let wanted = id.clone();
        let entry = match tokio::task::spawn_blocking(move || hub.list(None)).await {
            Ok(models) => models.into_iter().find(|m| m.id == wanted),
            Err(e) => return error(e),
        };
        let Some(entry) = entry else {
            return error(format!("There is no model '{id}'; see models_list."));
        };
        match &entry.availability {
            Availability::Ready => {
                return success(
                    format!("{} is already here.", entry.name),
                    json!({"id": id, "ready": true, "started": false}),
                );
            }
            Availability::Unavailable(why) => return error(why),
            Availability::NeedsSignIn => {
                return error(format!(
                    "{} needs a Hugging Face sign-in: call hf_connect with a Read token first.",
                    entry.name
                ));
            }
            Availability::Downloading { .. } => {}
            Availability::Download { .. } | Availability::NeedsTerms { .. } => {}
        }
        if self.hub.status(&id).is_some() || self.other_download_of(&id) {
            return error(format!(
                "{id} is already downloading; follow it with models_get_status."
            ));
        }
        let bytes = match &entry.availability {
            Availability::Download { bytes_left } => *bytes_left,
            _ => 0,
        };
        results(&self.model_results).remove(&id);
        let hub = Arc::clone(&self.hub);
        let finished = Arc::clone(&self.model_results);
        let job_id = id.clone();
        let engine_id = entry.engine_id.clone();
        let chat = entry.kind == Kind::Chat;
        tokio::spawn(async move {
            let text = match hub.get(&job_id, &|_| {}).await {
                Ok(true) if chat => format!(
                    "Downloaded and checked. Call refresh_models, then load_model {}.",
                    engine_id.as_deref().unwrap_or(&job_id)
                ),
                Ok(_) => "Downloaded and checked; it is ready.".to_owned(),
                Err(GetError::Cancelled) => {
                    "Stopped; models_get again carries on where it stopped.".to_owned()
                }
                Err(e) => format!("Failed: {e}"),
            };
            results(&finished).insert(job_id, text);
        });
        success(
            format!(
                "Download of {} started. Use models_get_status to follow it.",
                entry.name
            ),
            json!({"id": id, "started": true, "bytes": bytes}),
        )
    }

    #[tool(
        description = "Progress of model downloads started with models_get: for one id its state (downloading with bytes done and total) and how the last one ended; without id every download that is running or waiting.",
        annotations(
            title = "Model download status",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn models_get_status(
        &self,
        Parameters(params): Parameters<ModelStatusParams>,
    ) -> CallToolResult {
        if let Some(id) = params.id {
            let status = self.hub.status(&id);
            let last = results(&self.model_results).get(&id).cloned();
            let message = match (&status, &last) {
                (Some(_), _) => format!("{id} is downloading."),
                (None, Some(last)) => last.clone(),
                (None, None) => format!("No download of {id} is running."),
            };
            return success(
                message,
                json!({"id": id, "status": status, "last_result": last}),
            );
        }
        let hub = Arc::clone(&self.hub);
        let models = match tokio::task::spawn_blocking(move || hub.list(None)).await {
            Ok(models) => models,
            Err(e) => return error(e),
        };
        let downloads: Vec<Value> = models
            .iter()
            .filter_map(|m| {
                self.hub
                    .status(&m.id)
                    .map(|status| json!({"id": m.id, "status": status}))
            })
            .collect();
        success(
            format!("{} downloads running or waiting.", downloads.len()),
            json!({"downloads": downloads}),
        )
    }

    #[tool(
        description = "Stop the download of a model (running or waiting). The partial file is kept, so models_get continues where it stopped.",
        annotations(
            title = "Stop a model download",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn models_cancel(&self, Parameters(params): Parameters<ModelIdParams>) -> CallToolResult {
        let cancelled = self.hub.cancel(&params.id);
        success(
            if cancelled {
                format!("Stopping the download of {}.", params.id)
            } else {
                format!("No download of {} is running; nothing to stop.", params.id)
            },
            json!({"id": params.id, "cancelled": cancelled}),
        )
    }

    #[tool(
        description = "Whether a Hugging Face token is saved and whose it is. Some models ask you to sign in to Hugging Face before downloading; hf_connect saves a token. Never returns the token.",
        annotations(
            title = "Hugging Face status",
            read_only_hint = true,
            open_world_hint = true
        )
    )]
    async fn hf_status(&self) -> CallToolResult {
        let data = self.ctx.paths.data_dir().to_path_buf();
        let Some(token) = slimllm_core::hf::load(&data) else {
            return success(
                "Not connected to Hugging Face.",
                json!({"connected": false, "name": Value::Null}),
            );
        };
        let client = match slimllm_core::setup::download_client() {
            Ok(client) => client,
            Err(e) => return error(e),
        };
        match slimllm_core::hf::whoami(&client, &token).await {
            Ok(name) => success(
                format!("Connected to Hugging Face as {name}."),
                json!({"connected": true, "name": name}),
            ),
            Err(slimllm_core::hf::HfError::Refused) => success(
                "A token is saved but Hugging Face no longer accepts it; use hf_disconnect, then hf_connect.",
                json!({"connected": false, "name": Value::Null, "saved": true}),
            ),
            Err(e) => success(
                format!("A token is saved; Hugging Face could not confirm it now ({e})."),
                json!({"connected": true, "name": Value::Null}),
            ),
        }
    }

    #[tool(
        description = "Connect to Hugging Face with a Read token (made at huggingface.co/settings/tokens). It is checked with Hugging Face and saved only if accepted; one token serves Chat, Audio and Voice downloads. The token is never shown again. Ask the user for it; never invent one.",
        annotations(
            title = "Connect to Hugging Face",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn hf_connect(&self, Parameters(params): Parameters<HfConnectParams>) -> CallToolResult {
        let client = match slimllm_core::setup::download_client() {
            Ok(client) => client,
            Err(e) => return error(e),
        };
        match slimllm_core::hf::connect(self.ctx.paths.data_dir(), &client, &params.token).await {
            Ok(name) => success(
                format!("Connected to Hugging Face as {name}."),
                json!({"connected": true, "name": name}),
            ),
            Err(e) => error(e),
        }
    }

    #[tool(
        description = "Delete the saved Hugging Face token. Models that need a sign-in cannot be downloaded until hf_connect is called again.",
        annotations(
            title = "Disconnect from Hugging Face",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn hf_disconnect(&self) -> CallToolResult {
        forget_token(self.ctx.paths.data_dir())
    }
}

impl SlimServer {
    /// Whether setup_install or Audio's own download is fetching `id` right now (the same
    /// `.part` file the hub would write).
    fn other_download_of(&self, id: &str) -> bool {
        if crate::server_setup::downloading_model(&self.setup, id) {
            return true;
        }
        #[cfg(feature = "audio")]
        if let Some(audio) = &self.audio {
            return audio.is_downloading(id);
        }
        false
    }

    /// The reverse refusal: true while the hub is fetching `id`.
    pub(crate) fn hub_is_downloading(&self, id: &str) -> bool {
        self.hub.status(id).is_some()
    }
}

#[cfg(test)]
#[path = "server_models_tests.rs"]
mod tests;
