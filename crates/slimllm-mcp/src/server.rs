//! `slimllm mcp`: an MCP server that lets MCP hosts (Claude Code, Claude Desktop, other
//! agents) use SlimLLM's models and engine (task 6.4). It is a front end like the TUI: the
//! tools make ordinary `/v1/*` and router calls (the project plan 1.3.3), never a proxy.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, ProgressNotificationParam};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, tool, tool_router};
use serde::Serialize;
use slimllm_core::chat::ChatClient;
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::engine::{RouterClient, control};
use slimllm_core::paths::AppPaths;

pub use crate::server_names::*;
use crate::server_params::{
    ChatParams, LoadModelParams, LoadOutcome, ModelParams, OpenCliParams, RecentErrorsParams,
    wait_until_loaded,
};

#[path = "server_engine_tools.rs"]
mod engine_tools;

/// What the tools need: the loaded config, folders, where clients connect, and the slimllm
/// program (for `start_engine`).
pub struct ServerContext {
    pub config: Config,
    pub config_path: Option<PathBuf>,
    pub paths: AppPaths,
    pub client: ClientSettings,
    pub exe: PathBuf,
}

impl ServerContext {
    /// SlimLLM's own key, token and config files: tools that take a path refuse them (14.3).
    #[cfg(any(feature = "audio", feature = "voice"))]
    pub(crate) fn secrets(&self) -> slimllm_core::secret::SecretFiles {
        slimllm_core::secret::SecretFiles::new(self.paths.data_dir(), self.config_path.as_deref())
    }

    /// [`Self::secrets`]' refusal for `path`.
    #[cfg(any(feature = "audio", feature = "voice"))]
    pub(crate) fn refuse_secret(&self, path: &std::path::Path) -> Result<(), String> {
        self.secrets().refuse(path)
    }
}

#[derive(Clone)]
pub struct SlimServer {
    pub(crate) ctx: Arc<ServerContext>,
    pub(crate) tool_router: ToolRouter<Self>,
    pub(crate) spelling: Arc<std::sync::OnceLock<slimllm_core::spell::Speller>>,
    pub(crate) setup: crate::server_setup::SharedSetup,
    pub(crate) hub: Arc<crate::models_hub::Hub>,
    pub(crate) model_results: crate::server_models::SharedResults,
    pub(crate) own_keep: Arc<crate::server_keep_loaded::OwnKeep>,
    #[cfg(feature = "audio")]
    pub(crate) audio: Option<crate::server_audio::AudioRuntime>,
    pub(crate) images: Option<crate::server_images::ImageRuntime>,
    #[cfg(feature = "voice")]
    pub(crate) voice: Option<crate::server_voice::VoiceToolOptions>,
}

impl SlimServer {
    /// Builds the server with the tools `[mcp_server]` allows.
    #[cfg(feature = "audio")]
    pub fn new(ctx: ServerContext) -> slimllm_core::Result<Self> {
        let options = crate::server_audio::real_options(&ctx);
        let images = crate::server_images::real_runtime(&ctx);
        Self::build(
            ctx,
            Some(crate::server_audio::AudioRuntime::new(options)),
            images,
        )
    }

    /// Builds a server with fakeable Audio dependencies. Production callers should use
    /// [`SlimServer::new`], which installs the real engine and GPU lease adapters.
    #[cfg(feature = "audio")]
    pub fn new_with_audio(
        ctx: ServerContext,
        options: crate::server_audio::AudioRuntimeOptions,
    ) -> slimllm_core::Result<Self> {
        Self::build(
            ctx,
            Some(crate::server_audio::AudioRuntime::new(options)),
            None,
        )
    }

    /// Builds the server with the tools `[mcp_server]` allows.
    #[cfg(not(feature = "audio"))]
    pub fn new(ctx: ServerContext) -> slimllm_core::Result<Self> {
        let images = crate::server_images::real_runtime(&ctx);
        Self::build(ctx, images)
    }

    #[cfg(feature = "audio")]
    pub(crate) fn build(
        ctx: ServerContext,
        audio: Option<crate::server_audio::AudioRuntime>,
        images: Option<crate::server_images::ImageRuntime>,
    ) -> slimllm_core::Result<Self> {
        let settings = &ctx.config.mcp_server;
        check_grant_names(settings)?;
        if let Some(names) = &settings.enabled_tools
            && let Some(bad) = names.iter().find(|n| !ALL_TOOLS.contains(&n.as_str()))
        {
            return Err(slimllm_core::Error::Message(format!(
                "[mcp_server] enabled_tools: unknown tool '{bad}'; known: {}",
                ALL_TOOLS.join(", ")
            )));
        }
        let mut tool_router = Self::tool_router()
            + Self::catalog_router()
            + Self::saved_chat_actions_router()
            + Self::profiles_router()
            + Self::operations_router()
            + Self::client_tools_router()
            + Self::embeddings_router()
            + Self::spelling_router()
            + Self::setup_router()
            + Self::models_router()
            + Self::favorites_router()
            + Self::keep_loaded_router()
            + Self::updates_router()
            + Self::panes_router()
            + Self::window_router()
            + Self::chat_tools_router()
            + Self::engine_router();
        if audio.is_some() {
            tool_router += Self::audio_router();
        }
        if images.is_some() && ctx.config.images.enabled {
            tool_router += Self::all_images_router();
        }
        for &name in ALL_TOOLS {
            let enabled = settings
                .enabled_tools
                .as_ref()
                .is_none_or(|names| names.iter().any(|n| n == name));
            let control = ENGINE_CONTROL_TOOLS.contains(&name);
            if !enabled || (control && !settings.allow_engine_control) {
                tool_router.remove_route(name);
            }
        }
        if !ctx.config.audio.enabled {
            for name in AUDIO_TOOLS {
                tool_router.remove_route(name);
            }
        }
        let hub = Arc::new(crate::models_hub::Hub::new(
            ctx.config.clone(),
            ctx.paths.clone(),
            slimllm_core::config::config_file_path(ctx.config_path.as_deref()),
        ));
        Ok(Self {
            ctx: Arc::new(ctx),
            tool_router,
            spelling: Arc::default(),
            setup: Arc::default(),
            hub,
            model_results: Arc::default(),
            own_keep: Arc::default(),
            audio,
            images,
            #[cfg(feature = "voice")]
            voice: None,
        })
    }

    #[cfg(not(feature = "audio"))]
    pub(crate) fn build(
        ctx: ServerContext,
        images: Option<crate::server_images::ImageRuntime>,
    ) -> slimllm_core::Result<Self> {
        let settings = &ctx.config.mcp_server;
        check_grant_names(settings)?;
        if let Some(names) = &settings.enabled_tools
            && let Some(bad) = names.iter().find(|n| !ALL_TOOLS.contains(&n.as_str()))
        {
            return Err(slimllm_core::Error::Message(format!(
                "[mcp_server] enabled_tools: unknown tool '{bad}'; known: {}",
                ALL_TOOLS.join(", ")
            )));
        }
        let mut tool_router = Self::tool_router()
            + Self::catalog_router()
            + Self::saved_chat_actions_router()
            + Self::profiles_router()
            + Self::operations_router()
            + Self::client_tools_router()
            + Self::embeddings_router()
            + Self::spelling_router()
            + Self::setup_router()
            + Self::models_router()
            + Self::favorites_router()
            + Self::keep_loaded_router()
            + Self::updates_router()
            + Self::panes_router()
            + Self::window_router()
            + Self::chat_tools_router()
            + Self::engine_router();
        if images.is_some() && ctx.config.images.enabled {
            tool_router += Self::all_images_router();
        }
        for &name in ALL_TOOLS {
            let enabled = settings
                .enabled_tools
                .as_ref()
                .is_none_or(|names| names.iter().any(|n| n == name));
            let control = ENGINE_CONTROL_TOOLS.contains(&name);
            if !enabled || (control && !settings.allow_engine_control) {
                tool_router.remove_route(name);
            }
        }
        let hub = Arc::new(crate::models_hub::Hub::new(
            ctx.config.clone(),
            ctx.paths.clone(),
            slimllm_core::config::config_file_path(ctx.config_path.as_deref()),
        ));
        Ok(Self {
            ctx: Arc::new(ctx),
            tool_router,
            spelling: Arc::default(),
            setup: Arc::default(),
            hub,
            model_results: Arc::default(),
            own_keep: Arc::default(),
            images,
            #[cfg(feature = "voice")]
            voice: None,
        })
    }

    /// Adds the Voice tools (task 10.5) when `[voice] enabled` is on, honouring
    /// `[mcp_server] enabled_tools` like every other tool.
    #[cfg(feature = "voice")]
    #[must_use]
    pub fn with_voice(mut self, options: crate::server_voice::VoiceToolOptions) -> Self {
        if !self.ctx.config.voice.enabled {
            return self;
        }
        let mut voice = Self::voice_router();
        if let Some(names) = &self.ctx.config.mcp_server.enabled_tools {
            for &name in VOICE_TOOLS {
                if !names.iter().any(|n| n == name) {
                    voice.remove_route(name);
                }
            }
        }
        self.tool_router += voice;
        self.voice = Some(options);
        self
    }

    /// The names of the offered tools, in a stable order.
    #[must_use]
    pub fn tool_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.into_owned())
            .collect();
        names.sort();
        names
    }

    pub(crate) fn router(&self) -> slimllm_core::Result<RouterClient> {
        let client = &self.ctx.client;
        RouterClient::new(client.base_url.clone(), client.api_key.clone())
    }
}

/// JSON text plus the same value as structured content.
fn json_result(value: &impl Serialize) -> CallToolResult {
    match serde_json::to_value(value) {
        Ok(value) => CallToolResult::structured(value),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
    }
}

/// Engine problems are tool errors the model can read (`isError`), not protocol errors.
fn tool_error(error: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(error.to_string())])
}

fn done(text: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(text)])
}

#[tool_router]
impl SlimServer {
    #[tool(
        description = "List the GGUF models SlimLLM can run: from the running engine (with load status) or, when it is not running, the files in the models folder. Favorites (favorite_model) come first and are named in `favorites`.",
        annotations(title = "List models", read_only_hint = true, open_world_hint = false)
    )]
    async fn list_models(&self) -> CallToolResult {
        match control::list_models(&self.ctx.paths).await {
            Ok(list) => json_result(&list),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Show whether the SlimLLM engine (llama-server) is running, its API address, PIDs, which models are loaded, and how much GPU memory (engine_vram_mb) the engine and its model processes hold.",
        annotations(
            title = "Engine status",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn engine_status(&self) -> CallToolResult {
        match control::status(&self.ctx.paths).await {
            Ok(report) => json_result(&report),
            Err(error) => tool_error(error),
        }
    }
    #[tool(
        description = "Read SlimLLM's error log: crashes (with backtraces), failed commands, errors shown in the desktop app, and app runs that ended without a clean exit, from every part of SlimLLM. Newest last. Optional `max_lines` (default 200).",
        annotations(
            title = "Recent errors",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn recent_errors(
        &self,
        Parameters(params): Parameters<RecentErrorsParams>,
    ) -> CallToolResult {
        let log = slimllm_core::errlog::ErrorLog::open(&self.ctx.paths.logs_dir());
        let lines = params.max_lines.unwrap_or(200).clamp(1, 2000);
        json_result(&serde_json::json!({
            "path": log.path(),
            "text": log.recent(lines),
        }))
    }

    #[tool(
        description = "Ask a local model and get its whole answer. Give `prompt` (one question) or `messages` (a conversation). Optional: `model` (id from list_models; default: the configured or loaded model), `system` (a system prompt, or the name of a saved one), `max_tokens`, `temperature`. Loading a model can take a minute.",
        annotations(
            title = "Ask a local model",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn chat(
        &self,
        Parameters(params): Parameters<ChatParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        if let Err(error) = self.free_gpu_for_chat().await {
            return tool_error(error);
        }
        let request = match self.chat_request(params).await {
            Ok(request) => request,
            Err(error) => return tool_error(error),
        };
        let model = request.model.clone().unwrap_or_default();
        self.used_by_caller(&model);
        let client = match ChatClient::new(&self.ctx.client) {
            Ok(client) => client,
            Err(error) => return tool_error(error),
        };
        let answer = client.complete(&request);
        tokio::pin!(answer);
        let started = Instant::now();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let token = context.meta.get_progress_token();
        let result = loop {
            tokio::select! {
                result = &mut answer => break result,
                // Dropping `answer` closes the connection, so llama-server stops generating.
                () = context.ct.cancelled() => return tool_error("cancelled"),
                _ = tick.tick() => {
                    if let Some(token) = &token {
                        let seconds = started.elapsed().as_secs_f64().round();
                        let note = ProgressNotificationParam::new(token.clone(), seconds)
                            .with_message(format!("waiting for {model} ({seconds} s)"));
                        let _ = context.peer.notify_progress(note).await;
                    }
                }
            }
        };
        match result {
            Ok(completion) => {
                let mut result = done(completion.text.clone());
                result.structured_content = serde_json::to_value(&completion).ok();
                result
            }
            Err(error) => tool_error(error),
        }
    }
}
