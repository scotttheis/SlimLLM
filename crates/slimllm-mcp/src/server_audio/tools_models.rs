//! Audio MCP tools for the model picker (task 9.18, Rule 17): the catalog, downloads with
//! status and cancel, the user's own model folders, and forgetting the Hugging Face token.
//! A token is never accepted over MCP: the user types it into the desktop app.

use slimllm_audio::download::Progress;
use slimllm_audio::{hf_token, install, own_models};

use super::*;

/// The one download that may run at a time.
#[derive(Default)]
pub(crate) struct DownloadSlot {
    running: Option<(String, Cancel)>,
    progress: Progress,
    last: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioModelIdParams {
    /// Model id from audio_model_catalog.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioOwnModelParams {
    /// Full path of the folder with the model's .safetensors, config.json and tokenizer files.
    pub folder: String,
    /// Name to show; default is the folder name.
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioRenameModelParams {
    /// Installed model id from audio_list_models.
    pub id: String,
    /// The name to show; empty restores the short default name.
    pub name: String,
}

impl SlimServer {
    fn audio_dirs(&self) -> (PathBuf, PathBuf) {
        let data = self.ctx.paths.data_dir().to_path_buf();
        (
            self.ctx
                .config
                .audio
                .resolve_models_dir(self.ctx.paths.install_dir()),
            data,
        )
    }
}

fn slot_json(slot: &DownloadSlot) -> Value {
    json!({
        "running": slot.running.as_ref().map(|(id, _)| id.clone()),
        "progress": slot.progress,
        "last_result": slot.last,
    })
}

#[tool_router(router = audio_models_router, vis = "pub(super)")]
impl SlimServer {
    #[tool(
        description = "List every speech model Audio knows: installed ones, ones a download would add (with size and what they are good for), gated ones that need the user's Hugging Face sign-in in the desktop app, and the user's own folders. Exactly one is the default. Each entry carries its `licence`. Also shows a running download.",
        annotations(
            title = "Audio model catalog",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_model_catalog(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let (models, data) = self.audio_dirs();
        let slot = runtime
            .downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tool_data(json!({
            "models": install::catalog(&models, &data),
            "hugging_face_token_saved": hf_token::load(&data).is_some(),
            "download": slot_json(&slot),
        }))
    }

    #[tool(
        description = "Download a speech model from audio_model_catalog into the Audio models folder, in the background: files are resumed after an interruption and hash-checked; PyTorch files are then converted. Ask the user first: models can be several GB, and tell the user the model's licence first (shown in audio_model_catalog). Gated models need the token the user saves in the desktop app. Follow with audio_download_status.",
        annotations(
            title = "Download Audio model",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn audio_download_model(
        &self,
        Parameters(params): Parameters<AudioModelIdParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        if self.hub_is_downloading(&params.id) {
            return tool_error(format!(
                "{} is downloading through models_get; wait or call models_cancel.",
                params.id
            ));
        }
        let (models, data) = self.audio_dirs();
        let known = install::catalog(&models, &data)
            .into_iter()
            .find(|e| e.id == params.id && !e.own);
        let Some(entry) = known else {
            return tool_error(format!(
                "Unknown model '{}'; see audio_model_catalog.",
                params.id
            ));
        };
        if entry.availability == install::Availability::Installed {
            return tool_success("Already installed.", json!({"id": entry.id}));
        }
        let cancel = Cancel::new();
        {
            let mut slot = runtime
                .downloads
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((id, _)) = &slot.running {
                return tool_error(format!(
                    "{id} is downloading; wait or call audio_cancel_download."
                ));
            }
            slot.running = Some((params.id.clone(), cancel.clone()));
            slot.progress = Progress::default();
        }
        let downloads = Arc::clone(&runtime.downloads);
        let id = params.id.clone();
        tokio::spawn(async move {
            let progress_slot = Arc::clone(&downloads);
            let progress = move |p: Progress| {
                if let Ok(mut slot) = progress_slot.lock() {
                    slot.progress = p;
                }
            };
            let client = reqwest::Client::new();
            let result = install::install(&id, &models, &data, &client, &cancel, &progress).await;
            let mut slot = downloads
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            slot.running = None;
            slot.last = Some(match result {
                Ok(()) => format!("{id}: installed"),
                Err(error) => format!("{id}: {error}"),
            });
        });
        tool_success(
            "Download started. Use audio_download_status to follow it.",
            json!({"id": params.id}),
        )
    }

    #[tool(
        description = "Show the running Audio model download (bytes and files done) and the result of the last one.",
        annotations(
            title = "Audio download status",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_download_status(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let slot = runtime
            .downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tool_data(slot_json(&slot))
    }

    #[tool(
        description = "Stop the running Audio model download. The partial file is kept, so downloading again continues where it stopped.",
        annotations(
            title = "Cancel Audio download",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_cancel_download(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let slot = runtime
            .downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &slot.running {
            Some((id, cancel)) => {
                cancel.cancel();
                tool_success(format!("Stopping the download of {id}."), json!({"id": id}))
            }
            None => tool_error("No download is running."),
        }
    }

    #[tool(
        description = "Register a folder with the user's own speech model so Audio can load it. The folder needs .safetensors weights, config.json and (for Qwen3-TTS and VibeVoice) tokenizer.json; PyTorch files are refused. The folder is never changed.",
        annotations(
            title = "Add own Audio model",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_add_own_model(
        &self,
        Parameters(params): Parameters<AudioOwnModelParams>,
    ) -> CallToolResult {
        let folder = PathBuf::from(&params.folder);
        if !folder.is_absolute() {
            return tool_error("folder must be a full path.");
        }
        let (_, data) = self.audio_dirs();
        match own_models::add(&data, &folder, params.name.as_deref()) {
            Ok(model) => tool_success(
                format!("Added {} ({}).", model.name, model.engine),
                json!({"id": model.id, "engine": model.engine}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Give an installed speech model a name of your own (shown in the pickers and audio_list_models); an empty name restores its short default. Only the label changes, never the model id. Ask the user first.",
        annotations(
            title = "Rename Audio model",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn audio_rename_model(
        &self,
        Parameters(params): Parameters<AudioRenameModelParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        if !runtime
            .models(&self.ctx.config)
            .iter()
            .any(|model| model.id == params.id)
        {
            return tool_error(format!(
                "'{}' is not an installed model. Check audio_list_models.",
                params.id
            ));
        }
        let (_, data) = self.audio_dirs();
        let result = slimllm_audio::builtin::ModelNames::load(&data)
            .and_then(|mut names| names.rename(&params.id, &params.name).map(|()| names));
        match result {
            Ok(names) => tool_success(
                "Renamed.",
                json!({"id": params.id, "name": names.display(&params.id)}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Unregister one of the user's own Audio model folders (from audio_model_catalog). The folder and its files are not touched.",
        annotations(
            title = "Remove own Audio model",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_remove_own_model(
        &self,
        Parameters(params): Parameters<AudioModelIdParams>,
    ) -> CallToolResult {
        let (_, data) = self.audio_dirs();
        match own_models::remove(&data, &params.id) {
            Ok(true) => tool_success("Removed from the list.", json!({"id": params.id})),
            Ok(false) => tool_error(format!("'{}' is not one of your own models.", params.id)),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Delete the saved Hugging Face token (used only for gated speech models). The user can save a new one in the desktop app.",
        annotations(
            title = "Forget Hugging Face token",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_forget_token(&self) -> CallToolResult {
        let (_, data) = self.audio_dirs();
        crate::server_models::forget_token(&data)
    }
}

impl AudioRuntime {
    /// Whether `audio_download_model` is fetching `id` right now.
    pub(crate) fn is_downloading(&self, id: &str) -> bool {
        let slot = self
            .downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slot.running
            .as_ref()
            .is_some_and(|(running, _)| running == id)
    }
}
