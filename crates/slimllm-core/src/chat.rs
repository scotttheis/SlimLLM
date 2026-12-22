//! Streaming `POST /v1/chat/completions` against llama-server (or any OpenAI-compatible
//! server). Shapes follow the real b12069 output recorded in `docs/ENVIRONMENT.md`: SSE
//! `data:` lines with `choices[0].delta.content`, a last chunk with `finish_reason` and
//! `timings.predicted_per_second`, then `data: [DONE]`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::client::ClientSettings;
use crate::engine::ModelEntry;
use crate::{Error, Result};

/// One message as the API expects it. Assistant messages may carry `tool_calls`; `tool`
/// messages answer one call by `tool_call_id` (OpenAI shape).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WireMessage {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl WireMessage {
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_owned(),
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }
}

/// An OpenAI-style tool call made by the model. `arguments` is the JSON text exactly as the
/// model wrote it (it may be malformed; the tool-call loop checks it).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "function_kind")]
    pub kind: String,
    pub function: ToolFunction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolFunction {
    pub name: String,
    pub arguments: String,
}

fn function_kind() -> String {
    "function".into()
}

#[derive(Clone, Debug, Default)]
pub struct ChatRequest {
    pub model: Option<String>,
    pub messages: Vec<WireMessage>,
    /// Extra body fields such as sampler settings (`temperature`, `max_tokens`, ...).
    pub params: Map<String, Value>,
}

impl ChatRequest {
    /// Ask llama-server to generate after the final assistant message's text.
    pub fn prefill_answer(&mut self) {
        self.params
            .insert("continue_final_message".into(), json!("content"));
        self.params
            .insert("add_generation_prompt".into(), json!(false));
    }

    /// The streamed JSON body; `params` cannot override `model`, `messages` or `stream`.
    #[must_use]
    pub fn body(&self) -> Value {
        self.body_with(true)
    }

    /// Add information supplied while the model is answering.
    ///
    /// If no answer text exists yet and the latest message is from the user, append the
    /// information to that message. Otherwise keep the partial answer and add a user turn.
    /// Returns `true` when the existing user message was extended.
    #[must_use]
    pub fn append_interjection(&mut self, partial_answer: &str, text: &str) -> bool {
        if partial_answer.is_empty()
            && let Some(last) = self.messages.last_mut()
            && last.role == "user"
        {
            if !last.content.is_empty() {
                last.content.push_str("\n\n");
            }
            last.content.push_str(text);
            return true;
        }
        if !partial_answer.is_empty() {
            self.messages
                .push(WireMessage::new("assistant", partial_answer));
        }
        self.messages.push(WireMessage::new("user", text));
        false
    }

    fn body_with(&self, stream: bool) -> Value {
        let mut body = self.params.clone();
        body.insert("messages".into(), json!(self.messages));
        body.insert("stream".into(), Value::Bool(stream));
        if let Some(model) = &self.model {
            body.insert("model".into(), Value::String(model.clone()));
        }
        Value::Object(body)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StreamEvent {
    /// Next piece of the answer text.
    Content(String),
    /// A piece of a tool call (task 6.1 shape): the first piece of each call has `id` and
    /// `name`; `arguments` pieces are joined in order per `index`.
    ToolCallDelta {
        index: usize,
        id: Option<String>,
        name: Option<String>,
        arguments: String,
    },
    /// Tokens now in the context, counted by the engine (llama-server `timings`; sent
    /// with every piece when the request sets `timings_per_token`).
    Tokens(u64),
    /// The answer is complete.
    Done(Finish),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Finish {
    /// `stop`, `length`, ... as the server reported it.
    pub finish_reason: Option<String>,
    /// Generation speed from llama-server's `timings`, when present.
    pub tokens_per_sec: Option<f64>,
}

/// A whole non-streamed answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Completion {
    pub text: String,
    /// The model that answered, as the server reports it.
    pub model: Option<String>,
    pub finish_reason: Option<String>,
    /// OpenAI `usage` (`prompt_tokens`, `completion_tokens`, `total_tokens`).
    pub usage: Option<Value>,
    pub tool_calls: Vec<ToolCall>,
}

/// The model a chat uses when none was chosen: a loaded one, else the first listed.
#[must_use]
pub fn default_model(models: &[ModelEntry]) -> Option<String> {
    models
        .iter()
        .find(|m| m.status.as_deref() == Some("loaded"))
        .or_else(|| models.first())
        .map(|m| m.id.clone())
}

/// Asks the router for [`default_model`]; router mode needs a model name in every request.
pub async fn auto_model(settings: &ClientSettings) -> Result<String> {
    let router =
        crate::engine::RouterClient::new(settings.base_url.clone(), settings.api_key.clone())?;
    let models = router.models().await?;
    default_model(&models).ok_or_else(|| {
        Error::Message("the server lists no models; put .gguf files in models_dir".into())
    })
}

pub struct ChatClient {
    base_url: String,
    api_key: Option<String>,
    http: reqwest::Client,
}

impl ChatClient {
    pub fn new(settings: &ClientSettings) -> Result<Self> {
        // No total timeout: answers can stream for minutes, and loading a large model
        // before the first token can take a minute too. The user cancels instead.
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|error| Error::Message(format!("cannot create HTTP client: {error}")))?;
        Ok(Self {
            base_url: settings.base_url.clone(),
            api_key: settings.api_key.clone(),
            http,
        })
    }

    /// Sends the request and returns the reply stream. Dropping the stream closes the
    /// connection, which makes llama-server stop generating.
    pub async fn stream(&self, request: &ChatRequest) -> Result<ChatStream> {
        let response = self.send(&request.body()).await?;
        Ok(ChatStream {
            response,
            lines: SseLines::default(),
            finish: Finish::default(),
            pending: Vec::new(),
            finished: false,
        })
    }

    /// Sends the request without streaming and returns the whole answer. Dropping the
    /// future closes the connection, which makes llama-server stop generating.
    pub async fn complete(&self, request: &ChatRequest) -> Result<Completion> {
        let response = self.send(&request.body_with(false)).await?;
        let body: Value = response.json().await.map_err(|error| {
            Error::Message(format!("unexpected answer from the server: {error}"))
        })?;
        let choice = &body["choices"][0];
        let tool_calls = choice["message"]
            .get("tool_calls")
            .and_then(|calls| serde_json::from_value(calls.clone()).ok())
            .unwrap_or_default();
        Ok(Completion {
            text: choice["message"]["content"]
                .as_str()
                .unwrap_or("")
                .to_owned(),
            model: body["model"].as_str().map(str::to_owned),
            finish_reason: choice["finish_reason"].as_str().map(str::to_owned),
            usage: body.get("usage").cloned(),
            tool_calls,
        })
    }

    async fn send(&self, body: &Value) -> Result<reqwest::Response> {
        let url = format!("{}/v1/chat/completions", self.base_url);
        let mut builder = self.http.post(&url).json(body);
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }
        let response = builder.send().await.map_err(|error| {
            Error::Message(format!(
                "cannot reach the server at {}: {error}",
                self.base_url
            ))
        })?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(Error::Message(http_error_message(status, &body)));
        }
        Ok(response)
    }
}

/// "401 Unauthorized: Invalid API Key" from llama-server's `{"error":{"message":...}}`.
fn http_error_message(status: reqwest::StatusCode, body: &str) -> String {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| error_text(&v))
        .unwrap_or_else(|| body.trim().chars().take(300).collect());
    let hint = if status == reqwest::StatusCode::UNAUTHORIZED {
        " (check the API key: --key, SLIMLLM_KEY or [client] key)"
    } else {
        ""
    };
    format!("server answered {status}: {message}{hint}")
}

fn error_text(value: &Value) -> Option<String> {
    let error = value.get("error")?;
    Some(
        error
            .get("message")
            .and_then(Value::as_str)
            .map_or_else(|| error.to_string(), str::to_owned),
    )
}

pub struct ChatStream {
    response: reqwest::Response,
    lines: SseLines,
    finish: Finish,
    /// Events parsed but not yet returned, oldest first.
    pending: Vec<StreamEvent>,
    finished: bool,
}

impl ChatStream {
    /// The next event; `None` after [`StreamEvent::Done`] or an error.
    pub async fn next(&mut self) -> Option<Result<StreamEvent>> {
        loop {
            if !self.pending.is_empty() {
                return Some(Ok(self.pending.remove(0)));
            }
            if self.finished {
                return None;
            }
            let chunk = match self.response.chunk().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) => {
                    self.finished = true;
                    return Some(Err(Error::Message(
                        "the server closed the connection before the answer was complete".into(),
                    )));
                }
                Err(error) => {
                    self.finished = true;
                    return Some(Err(Error::Message(format!(
                        "connection to the server failed: {error}"
                    ))));
                }
            };
            for data in self.lines.push(&chunk) {
                if let Err(error) = self.handle_data(&data) {
                    self.finished = true;
                    self.pending.clear();
                    return Some(Err(error));
                }
                if self.finished {
                    break;
                }
            }
        }
    }

    fn handle_data(&mut self, data: &str) -> Result<()> {
        if data == "[DONE]" {
            self.pending
                .push(StreamEvent::Done(std::mem::take(&mut self.finish)));
            self.finished = true;
            return Ok(());
        }
        let value: Value = serde_json::from_str(data).map_err(|error| {
            Error::Message(format!(
                "unreadable chunk from the server ({error}): {data}"
            ))
        })?;
        if let Some(message) = error_text(&value) {
            return Err(Error::Message(format!("server error: {message}")));
        }
        let choice = value.pointer("/choices/0");
        if let Some(text) = choice
            .and_then(|c| c.pointer("/delta/content"))
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        {
            self.pending.push(StreamEvent::Content(text.to_owned()));
        }
        // `delta.reasoning_content` (thinking models) is not answer text and is skipped.
        for call in choice
            .and_then(|c| c.pointer("/delta/tool_calls"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let text = |pointer: &str| {
                call.pointer(pointer)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            };
            self.pending.push(StreamEvent::ToolCallDelta {
                index: call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize,
                id: text("/id"),
                name: text("/function/name"),
                arguments: text("/function/arguments").unwrap_or_default(),
            });
        }
        if let Some(reason) = choice
            .and_then(|c| c.get("finish_reason"))
            .and_then(Value::as_str)
        {
            self.finish.finish_reason = Some(reason.to_owned());
        }
        if let Some(tokens) = context_tokens(&value) {
            self.pending.push(StreamEvent::Tokens(tokens));
        }
        if let Some(speed) = value
            .pointer("/timings/predicted_per_second")
            .and_then(Value::as_f64)
        {
            self.finish.tokens_per_sec = Some(speed);
        }
        Ok(())
    }
}

/// Cached plus newly read prompt tokens plus the answer so far.
fn context_tokens(value: &Value) -> Option<u64> {
    let count = |name: &str| value.get("timings")?.get(name)?.as_u64();
    Some(count("cache_n")? + count("prompt_n")? + count("predicted_n")?)
}

/// Splits an SSE byte stream into `data:` payloads. Works on bytes so a UTF-8 character
/// split between two network chunks is decoded only once it is complete.
#[derive(Default)]
pub struct SseLines {
    buffer: Vec<u8>,
}

impl SseLines {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buffer.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\n', '\r']);
            if let Some(data) = line.strip_prefix("data:") {
                out.push(data.strip_prefix(' ').unwrap_or(data).to_owned());
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "chat_tests.rs"]
mod tests;
