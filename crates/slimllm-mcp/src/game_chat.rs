//! OpenAI-compatible chat for remote programs that need SlimLLM's configured MCP tools.

use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use slimllm_core::chat::{ChatClient, ChatRequest, ToolCall, WireMessage};
use tokio::sync::{Semaphore, oneshot};

use crate::SlimServer;
use crate::auth::AuthorizedKey;
use crate::client::{ClientHooks, McpManager};
use crate::toolloop::{Approval, Approver, ChatApprovals, DEFAULT_MAX_TOOL_ROUNDS, ToolLoop};

pub(crate) const MAX_REQUEST_BYTES: usize = 1024 * 1024;

#[derive(Clone)]
pub(crate) struct GameChatState {
    server: SlimServer,
    tool_chats: std::sync::Arc<Semaphore>,
    timeout: Duration,
}

impl GameChatState {
    pub fn new(server: SlimServer) -> Self {
        let limits = &server.ctx.config.mcp_server;
        let max_chats = limits.max_chats;
        let timeout = Duration::from_secs(limits.request_secs);
        Self {
            server,
            tool_chats: std::sync::Arc::new(Semaphore::new(max_chats)),
            timeout,
        }
    }
}

#[derive(Debug, Deserialize)]
struct OpenAiRequest {
    #[serde(default)]
    model: Option<String>,
    messages: Vec<IncomingMessage>,
    #[serde(default)]
    stream: bool,
    #[serde(default)]
    use_mcp_tools: bool,
    #[serde(flatten)]
    params: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
struct IncomingMessage {
    role: String,
    #[serde(default)]
    content: Option<Value>,
    #[serde(default)]
    tool_calls: Vec<ToolCall>,
    #[serde(default)]
    tool_call_id: Option<String>,
}

impl IncomingMessage {
    fn into_wire(self) -> Result<WireMessage, String> {
        if !matches!(
            self.role.as_str(),
            "system" | "developer" | "user" | "assistant" | "tool"
        ) {
            return Err(format!("unsupported message role '{}'.", self.role));
        }
        let content = match self.content {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(content)) => content,
            Some(_) => return Err("only text message content is supported.".into()),
        };
        Ok(WireMessage {
            role: self.role,
            content,
            tool_calls: self.tool_calls,
            tool_call_id: self.tool_call_id,
        })
    }
}

pub(crate) async fn complete(State(state): State<GameChatState>, request: Request) -> Response {
    let started = Instant::now();
    let authorized = request.extensions().get::<AuthorizedKey>().cloned();
    let body = match tokio::time::timeout(
        state.timeout,
        to_bytes(request.into_body(), MAX_REQUEST_BYTES),
    )
    .await
    {
        Ok(Ok(body)) => body,
        Ok(Err(error)) => {
            return api_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("request body exceeds 1 MiB or could not be read: {error}"),
            );
        }
        Err(_) => {
            return api_error(
                StatusCode::REQUEST_TIMEOUT,
                "request body was not received before the chat deadline.".into(),
            );
        }
    };
    let mut incoming: OpenAiRequest = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(error) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                format!("invalid chat completion request: {error}"),
            );
        }
    };
    if incoming.stream {
        return api_error(
            StatusCode::BAD_REQUEST,
            "streaming is not supported by this endpoint; set `stream` to false or omit it.".into(),
        );
    }
    if incoming.messages.is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "messages must not be empty.".into(),
        );
    }
    let mut messages = Vec::with_capacity(incoming.messages.len());
    for message in incoming.messages {
        match message.into_wire() {
            Ok(message) => messages.push(message),
            Err(error) => return api_error(StatusCode::BAD_REQUEST, error),
        }
    }

    // The request cannot supply or widen the tool schema; tools are sourced from the
    // configured MCP servers and intersected with this key's named grant.
    for key in [
        "tools",
        "tool_choice",
        "parallel_tool_calls",
        "stream",
        "use_mcp_tools",
    ] {
        incoming.params.remove(key);
    }
    let chat = ChatRequest {
        model: incoming.model.clone(),
        messages,
        params: incoming.params,
    };
    let client = match ChatClient::new(&state.server.ctx.client) {
        Ok(client) => client,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    };

    let remaining = state.timeout.saturating_sub(started.elapsed());
    if remaining.is_zero() {
        return api_error(
            StatusCode::GATEWAY_TIMEOUT,
            "chat request timed out.".into(),
        );
    }
    let answer = if incoming.use_mcp_tools {
        match run_with_tools(&state, &client, chat, authorized, started).await {
            Ok(answer) => answer,
            Err((status, error)) => return api_error(status, error),
        }
    } else {
        match tokio::time::timeout(remaining, client.complete(&chat)).await {
            Ok(Ok(done)) => Answer {
                text: done.text,
                finish_reason: done.finish_reason,
                usage: done.usage,
            },
            Ok(Err(error)) => return api_error(StatusCode::BAD_GATEWAY, error.to_string()),
            Err(_) => {
                return api_error(
                    StatusCode::GATEWAY_TIMEOUT,
                    "chat request timed out.".into(),
                );
            }
        }
    };
    let model = incoming
        .model
        .or(state.server.ctx.client.model.clone())
        .unwrap_or_default();
    let id = format!("chatcmpl-slimllm-{}", unix_seconds());
    let mut reply = json!({
        "id": id,
        "object": "chat.completion",
        "created": unix_seconds(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": answer.text},
            // A game has to know when its answer was cut off ("length").
            "finish_reason": answer.finish_reason.as_deref().unwrap_or("stop")
        }]
    });
    if let Some(usage) = answer.usage {
        reply["usage"] = usage;
    }
    Json(reply).into_response()
}

/// What the engine said, as far as the reply passes it on.
struct Answer {
    text: String,
    finish_reason: Option<String>,
    usage: Option<serde_json::Value>,
}

async fn run_with_tools(
    state: &GameChatState,
    client: &ChatClient,
    request: ChatRequest,
    authorized: Option<AuthorizedKey>,
    started: Instant,
) -> Result<Answer, (StatusCode, String)> {
    let _permit = state.tool_chats.clone().try_acquire_owned().map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "all configured MCP tool chat slots are busy; retry shortly.".into(),
        )
    })?;
    let remaining = state.timeout.saturating_sub(started.elapsed());
    if remaining.is_zero() {
        return Err((
            StatusCode::GATEWAY_TIMEOUT,
            "chat request timed out.".into(),
        ));
    }
    let startup_secs = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    let mut entries = state.server.ctx.config.mcp.clone();
    if !entries.iter().any(|entry| entry.enabled) {
        return Err((
            StatusCode::BAD_REQUEST,
            "use_mcp_tools is true, but no enabled [[mcp]] servers are configured.".into(),
        ));
    }
    // MCP connection startup happens before the tool loop. Cap each configured startup
    // budget by the request's remaining whole seconds so a long timeout_secs cannot
    // silently extend a short game-chat deadline.
    for entry in &mut entries {
        entry.timeout_secs = entry.timeout_secs.min(startup_secs);
    }

    let (manager, _events) = McpManager::start(
        &entries,
        state.server.ctx.paths.logs_dir(),
        ClientHooks::default(),
    )
    .await;
    let (cleanup_tx, cleanup_rx) = oneshot::channel();
    let cleanup_manager = manager.clone();
    let cleanup = tokio::spawn(async move {
        let _ = cleanup_rx.await;
        cleanup_manager.shutdown().await;
    });
    let mut cleanup_guard = CleanupGuard(Some(cleanup_tx));

    // A remote key with no name or no explicit grant has an empty grant set. Only the
    // unauthenticated loopback route preserves the local configured auto-approval behavior.
    let granted = authorized.as_ref().map(|key| key.allowed_tools.as_ref());
    let allowed: HashSet<String> = manager
        .tools()
        .await
        .into_iter()
        .filter_map(|(qualified, _)| {
            let (entry, tool) = manager.resolve(&qualified)?;
            (entry.auto_approved(&tool) && granted.is_none_or(|names| names.contains(&qualified)))
                .then_some(qualified)
        })
        .collect();
    let tool_loop = ToolLoop {
        window: None,
        client,
        manager: &manager,
        max_tool_rounds: state
            .server
            .ctx
            .config
            .client
            .max_tool_rounds
            .unwrap_or(DEFAULT_MAX_TOOL_ROUNDS),
        enabled: Some(&allowed),
        web: None,
        computer: None,
        picture: false,
        disabled: None,
    };
    let mut approver = DenyApprover;
    let mut approvals = ChatApprovals::default();
    let mut events = |_| {};
    let remaining = state.timeout.saturating_sub(started.elapsed());
    let result = if remaining.is_zero() {
        Err("chat request timed out.".to_owned())
    } else {
        match tokio::time::timeout(
            remaining,
            tool_loop.run(request, &mut approvals, &mut approver, &mut events),
        )
        .await
        {
            Ok(Ok(outcome)) => outcome
                .messages
                .into_iter()
                .rev()
                .find(|message| message.role == "assistant" && message.tool_calls.is_empty())
                .map(|message| Answer {
                    text: message.content,
                    finish_reason: outcome.finish.finish_reason,
                    // The loop adds up several engine turns; no single count is right.
                    usage: None,
                })
                .ok_or_else(|| "the tool loop ended without a final assistant answer.".into()),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Err("chat request timed out.".into()),
        }
    };
    cleanup_guard.0.take().map(|sender| sender.send(()));
    let _ = cleanup.await;
    result.map_err(|error| {
        let status = if error.contains("chat request timed out") {
            StatusCode::GATEWAY_TIMEOUT
        } else {
            StatusCode::BAD_GATEWAY
        };
        (status, error)
    })
}

struct DenyApprover;

impl Approver for DenyApprover {
    async fn approve(&mut self, _call: &crate::toolloop::PendingCall) -> Approval {
        Approval::Deny
    }
}

struct CleanupGuard(Option<oneshot::Sender<()>>);

impl Drop for CleanupGuard {
    fn drop(&mut self) {
        if let Some(sender) = self.0.take() {
            let _ = sender.send(());
        }
    }
}

fn api_error(status: StatusCode, message: String) -> Response {
    (
        status,
        Json(json!({"error": {"message": message, "type": "slimllm_error"}})),
    )
        .into_response()
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
