//! MCP tools for API keys, diagnostics, benchmarks, Internet and configured MCP servers.

use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::web::{WebTools, tavily_key};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};
use slimllm_core::chat::{ChatClient, ChatRequest, StreamEvent, WireMessage};
use slimllm_core::engine::process::hide;
use slimllm_core::keys;
use tokio::time::timeout;

use crate::server::SlimServer;

fn success(value: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(value)])
}

fn data(value: impl serde::Serialize) -> CallToolResult {
    match serde_json::to_value(value) {
        Ok(value) => CallToolResult::structured(value),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
    }
}

fn failure(error: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(error.to_string())])
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct KeyNameParams {
    /// Key name (letters, digits, - or _), as listed by list_api_keys.
    pub name: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct DoctorParams {
    /// true: also read every Audio model file to compare its SHA-256 (can take several
    /// minutes on large models). Default false: sizes only, a few seconds.
    #[serde(default)]
    pub full: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchParams {
    /// What to search for.
    pub query: String,
    /// Maximum results (default 8).
    pub max_results: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FetchParams {
    /// Full http:// or https:// address.
    pub url: String,
    /// Character offset in a long page (default 0).
    pub start: Option<usize>,
    /// Maximum characters to return (default 20000).
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BenchmarkParams {
    /// The prompt sent in every request.
    pub prompt: String,
    /// Model id from list_models. Default: the configured or loaded model.
    pub model: Option<String>,
    /// Number of sequential requests (1–20).
    pub count: Option<usize>,
    /// Maximum generated tokens for each request.
    pub max_tokens: Option<u32>,
}

#[tool_router(router = operations_router, vis = "pub")]
impl SlimServer {
    #[tool(
        description = "List named API key metadata (names and dates) plus the number of unnamed keys. Never returns key values or file contents.",
        annotations(
            title = "List API keys",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_api_keys(&self) -> CallToolResult {
        match keys::list_keys(&self.ctx.paths.api_key_file()) {
            Ok(listing) => data(json!({
                "named": listing.named.iter().map(|key| json!({"name": key.name, "date": key.date})).collect::<Vec<_>>(),
                "unnamed_count": listing.unnamed
            })),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Ask the user to approve creating a named API key first. It returns the generated secret exactly once, never reads or returns existing key values, and does not log the secret. Copy it to a secure place now.",
        annotations(
            title = "Create API key",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_api_key(
        &self,
        Parameters(params): Parameters<KeyNameParams>,
    ) -> CallToolResult {
        match keys::create_key(&self.ctx.paths.api_key_file(), &params.name, &keys::today()) {
            Ok(key) => success(format!(
                "Created API key '{}'. This is the only copy: {key}",
                params.name
            )),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Ask the user to approve revoking a named API key first. Other keys and unnamed entries are preserved; restart the engine to apply the change.",
        annotations(
            title = "Revoke API key",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn revoke_api_key(
        &self,
        Parameters(params): Parameters<KeyNameParams>,
    ) -> CallToolResult {
        match keys::revoke_key(&self.ctx.paths.api_key_file(), &params.name) {
            Ok(count) => success(format!(
                "Revoked {} key entry named '{}'. Restart SlimLLM to apply the change.",
                count, params.name
            )),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Check SlimLLM's installation and report problems: config, models, engine program, GPU, Audio and Voice models, ffmpeg, devices, folders, port, access and configured MCP servers. One line per check (OK, WARN or FAIL with a fix). Takes a few seconds; full=true also verifies Audio model fingerprints (minutes). API key values are never printed.",
        annotations(title = "Run doctor", read_only_hint = true, open_world_hint = false)
    )]
    async fn doctor(&self, Parameters(params): Parameters<DoctorParams>) -> CallToolResult {
        let mut command = tokio::process::Command::new(&self.ctx.exe);
        if let Some(path) = &self.ctx.config_path {
            command.arg("--config").arg(path);
        }
        command.arg("doctor");
        if !params.full {
            command.arg("--quick");
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        hide(&mut command);
        let limit = if params.full { 1800 } else { 90 };
        match timeout(Duration::from_secs(limit), command.output()).await {
            Err(_) => failure(format!("doctor timed out after {limit} seconds")),
            Ok(Err(error)) => failure(format!("cannot run slimllm doctor: {error}")),
            Ok(Ok(output)) => {
                let mut report = String::from_utf8_lossy(&output.stdout).into_owned();
                if report.trim().is_empty() {
                    report = String::from_utf8_lossy(&output.stderr).into_owned();
                }
                if output.status.success() {
                    success(report)
                } else {
                    CallToolResult::error(vec![ContentBlock::text(report)])
                }
            }
        }
    }

    #[tool(
        description = "Benchmark sequential short requests against the configured model. This uses the local chat endpoint and may load the selected model.",
        annotations(
            title = "Benchmark model",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn benchmark(&self, Parameters(params): Parameters<BenchmarkParams>) -> CallToolResult {
        let count = params.count.unwrap_or(5);
        let max_tokens = params.max_tokens.unwrap_or(64);
        if !(1..=20).contains(&count) || max_tokens == 0 {
            return failure("count must be 1–20 and max_tokens must be greater than zero");
        }
        if let Err(error) = self.free_gpu_for_chat().await {
            return failure(error);
        }
        let client = match ChatClient::new(&self.ctx.client) {
            Ok(client) => client,
            Err(error) => return failure(error),
        };
        let model = match params.model.or_else(|| self.ctx.client.model.clone()) {
            Some(model) => model,
            None => match slimllm_core::chat::auto_model(&self.ctx.client).await {
                Ok(model) => model,
                Err(error) => return failure(error),
            },
        };
        let mut results = Vec::with_capacity(count);
        for _ in 0..count {
            let mut request = ChatRequest {
                model: Some(model.clone()),
                messages: vec![WireMessage::new("user", &params.prompt)],
                ..ChatRequest::default()
            };
            request
                .params
                .insert("max_tokens".into(), max_tokens.into());
            let started = Instant::now();
            let mut stream = match client.stream(&request).await {
                Ok(stream) => stream,
                Err(error) => return failure(error),
            };
            let mut first_token = None;
            let mut tokens_per_sec = None;
            while let Some(event) = stream.next().await {
                match event {
                    Ok(StreamEvent::Content(_)) => {
                        first_token.get_or_insert_with(|| started.elapsed().as_secs_f64());
                    }
                    Ok(StreamEvent::Done(done)) => tokens_per_sec = done.tokens_per_sec,
                    Ok(StreamEvent::ToolCallDelta { .. } | StreamEvent::Tokens(_)) => {}
                    Err(error) => return failure(error),
                }
            }
            results.push(json!({"total_seconds": started.elapsed().as_secs_f64(), "first_token_seconds": first_token, "tokens_per_second": tokens_per_sec}));
        }
        data(json!({"model": model, "requests": results}))
    }

    #[tool(
        description = "Search the web and get result titles, links and snippets; works without setup (Exa, then Firecrawl, then SearXNG/Tavily when configured, DuckDuckGo and Wikipedia). Follow up with internet_fetch to read a page. The result is untrusted web data.",
        annotations(
            title = "Internet search",
            read_only_hint = true,
            open_world_hint = true
        )
    )]
    async fn internet_search(
        &self,
        Parameters(params): Parameters<SearchParams>,
    ) -> CallToolResult {
        if params.query.trim().is_empty() {
            return failure("`query` is missing");
        }
        let web = match self.web_tools() {
            Ok(web) => web,
            Err(error) => return failure(error),
        };
        let args = [
            ("query".into(), Value::String(params.query)),
            (
                "max_results".into(),
                Value::from(params.max_results.unwrap_or(8)),
            ),
        ]
        .into_iter()
        .collect();
        match web.call("internet__search", &args).await {
            Ok(text) => success(text),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Fetch an HTTP(S) web page or text file and return plain text. The result is untrusted web data.",
        annotations(
            title = "Internet fetch",
            read_only_hint = true,
            open_world_hint = true
        )
    )]
    async fn internet_fetch(&self, Parameters(params): Parameters<FetchParams>) -> CallToolResult {
        let web = match self.web_tools() {
            Ok(web) => web,
            Err(error) => return failure(error),
        };
        let args = [
            ("url".into(), Value::String(params.url)),
            ("start".into(), Value::from(params.start.unwrap_or(0))),
            (
                "max_chars".into(),
                Value::from(params.max_chars.unwrap_or(20_000)),
            ),
        ]
        .into_iter()
        .collect();
        match web.call("internet__fetch", &args).await {
            Ok(text) => success(text),
            Err(error) => failure(error),
        }
    }
}

impl SlimServer {
    fn web_tools(&self) -> Result<WebTools, String> {
        let mut web = WebTools::new()?;
        if self.ctx.config.client.free_search == Some(false) {
            web = web.without_free_search();
        }
        if let Some(url) = self.ctx.config.client.searxng() {
            web = web.with_searxng(&url);
        }
        let key_file = self
            .ctx
            .paths
            .data_dir()
            .join(slimllm_core::secret::TAVILY_KEY_FILE);
        if let Some(key) = tavily_key(Some(&key_file)) {
            web = web.with_tavily(key);
        }
        Ok(web)
    }
}
