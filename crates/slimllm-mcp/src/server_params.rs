//! Tool inputs of `slimllm mcp` (their JSON schemas are generated from these types), and
//! turning `chat` inputs into a request.

use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use slimllm_core::chat::{ChatRequest, WireMessage, auto_model};
use slimllm_core::presets::PresetFile;

use crate::SlimServer;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ChatParams {
    /// One question for the model (added after `messages`, if both are given).
    pub prompt: Option<String>,
    /// A conversation: objects with `role` (`user`, `assistant` or `system`) and `content`.
    pub messages: Option<Vec<ChatMessageParam>>,
    /// Model id from list_models. Default: the configured or loaded model.
    pub model: Option<String>,
    /// System prompt text, or the name of a system prompt saved in SlimLLM.
    pub system: Option<String>,
    /// Name of a sampler preset saved in SlimLLM.
    pub preset: Option<String>,
    /// Longest answer in tokens.
    pub max_tokens: Option<u32>,
    /// Sampling temperature, e.g. 0.2 for focused answers.
    pub temperature: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ChatMessageParam {
    /// `user`, `assistant` or `system`.
    pub role: String,
    /// The message text.
    pub content: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RecentErrorsParams {
    /// How many of the newest lines to return (default 200, at most 2000).
    pub max_lines: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenCliParams {
    /// Model id from list_models (default: [client] model, then the loaded model).
    pub model: Option<String>,
    /// Like the CLI button with .MD lit: read the chosen agents file (see chat_tools).
    /// Default false: the terminal reads no agents file.
    pub use_agents_file: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelParams {
    /// Model id from list_models.
    pub model: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LoadModelParams {
    /// Model id from list_models.
    pub model: String,
    /// Seconds to wait for the model to finish loading (default 180, at most 600; 0 returns
    /// at once while it loads).
    pub wait_seconds: Option<u64>,
}

/// How `load_model` ended after asking the router to load.
pub enum LoadOutcome {
    Loaded,
    StillLoading,
    /// The router stopped loading it (out of memory, a bad file): the reason is in the logs.
    Failed,
}

/// Follows `GET /models` until `model` is loaded, stopped loading, or `wait` passed (14.5:
/// agents otherwise had to poll engine_status and some gave up while it still loaded).
pub async fn wait_until_loaded(
    router: &slimllm_core::engine::RouterClient,
    model: &str,
    wait: std::time::Duration,
) -> LoadOutcome {
    let start = std::time::Instant::now();
    loop {
        let status = router.models().await.ok().and_then(|models| {
            models
                .into_iter()
                .find(|entry| entry.id == model)
                .and_then(|entry| entry.status)
        });
        match status.as_deref() {
            Some("loaded") => return LoadOutcome::Loaded,
            // The router may still show the old state for a moment after the request.
            Some("unloaded") if start.elapsed() > std::time::Duration::from_secs(3) => {
                return LoadOutcome::Failed;
            }
            _ => {}
        }
        if start.elapsed() >= wait {
            return LoadOutcome::StillLoading;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

impl SlimServer {
    pub(crate) async fn chat_request(
        &self,
        params: ChatParams,
    ) -> slimllm_core::Result<ChatRequest> {
        let presets = PresetFile::load(&self.ctx.paths.chat_presets_file())?;
        let mut messages = Vec::new();
        if let Some(system) = params.system.filter(|s| !s.trim().is_empty()) {
            // A saved system prompt by name, else the text itself.
            let text = presets
                .system_prompt(&system)
                .map_or(system.clone(), |p| p.prompt.clone());
            messages.push(WireMessage::new("system", text));
        }
        for message in params.messages.unwrap_or_default() {
            messages.push(WireMessage::new(&message.role, message.content));
        }
        if let Some(prompt) = params.prompt {
            messages.push(WireMessage::new("user", prompt));
        }
        if !messages.iter().any(|m| m.role == "user") {
            return Err(slimllm_core::Error::Message(
                "give `prompt` or `messages` with at least one user message".into(),
            ));
        }
        let mut request_params = match &params.preset {
            None => serde_json::Map::new(),
            Some(name) => presets
                .preset(name)
                .ok_or_else(|| {
                    let known: Vec<&str> =
                        presets.presets.iter().map(|p| p.name.as_str()).collect();
                    slimllm_core::Error::Message(format!(
                        "no preset named '{name}'; known: {}",
                        known.join(", ")
                    ))
                })?
                .params(),
        };
        if let Some(max) = params.max_tokens {
            request_params.insert("max_tokens".into(), max.into());
        }
        if let Some(temperature) = params.temperature {
            request_params.insert("temperature".into(), temperature.into());
        }
        let model = match params.model.or_else(|| self.ctx.client.model.clone()) {
            Some(model) => model,
            None => auto_model(&self.ctx.client).await?,
        };
        Ok(ChatRequest {
            model: Some(model),
            messages,
            params: request_params,
        })
    }
}
