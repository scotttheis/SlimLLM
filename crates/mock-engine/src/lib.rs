//! Fake llama-server for SlimLLM tests. No GPU or model needed.
//!
//! Response shapes copy what the real b12069 engine returned in tasks 1.3 and 2.3
//! (see `docs/ENVIRONMENT.md`).

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser, ValueEnum};
use serde_json::{Value, json};
use tokio::net::TcpListener;

pub mod binaries;
pub mod embeddings;
pub mod mcp;
mod mcp_ask;
mod mcp_era;
pub mod mcp_http;
mod models;
mod tools;

use models::{ModelState, load, models, unload};

use tools::ToolReply;

/// Model id reported by `/v1/models` and used when a request names none; loaded at start.
pub const MOCK_MODEL_ID: &str = "mock-model";
/// Second listed model, unloaded at start (model switching tests).
pub const MOCK_MODEL_2_ID: &str = "mock-model-2";

/// Words of every reply; streamed one chunk per word.
const REPLY_WORDS: [&str; 4] = ["Hello", " from", " mock", " engine."];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum StartupMode {
    /// Do not bind the port until the delay has passed (what llama-server b12069 does).
    #[default]
    DelayedListener,
    /// Bind at once; `/health` returns 503 until the delay has passed.
    Http503,
}

#[derive(Clone, Debug, Parser)]
#[command(
    name = "mock-engine",
    version,
    about = "Fake llama-server for SlimLLM tests"
)]
pub struct Args {
    #[arg(long, default_value_t = 8080)]
    pub port: u16,
    /// Time until the engine is ready.
    #[arg(long, default_value_t = 0)]
    pub startup_delay_ms: u64,
    /// Exit with code 1 this many seconds after becoming ready (simulates a crash).
    #[arg(long)]
    pub crash_after_secs: Option<u64>,
    #[arg(long, value_enum, default_value_t = StartupMode::DelayedListener)]
    pub startup_mode: StartupMode,
    /// Time a request naming the unloaded listed model spends "loading" it
    /// (`GET /models` shows `loading` meanwhile), like the router switching models.
    #[arg(long, default_value_t = 0)]
    pub load_delay_ms: u64,
    #[command(flatten)]
    pub router: IgnoredRouterArgs,
}

/// Router arguments SlimLLM passes to the real engine; accepted and ignored so the mock can
/// stand in for `engine.command` in CLI tests.
#[derive(Clone, Debug, Default, clap::Args)]
pub struct IgnoredRouterArgs {
    #[arg(long, hide = true)]
    pub host: Option<String>,
    #[arg(long, hide = true)]
    pub models_dir: Option<String>,
    #[arg(long, hide = true)]
    pub models_preset: Option<String>,
    #[arg(long, hide = true)]
    pub models_max: Option<String>,
    #[arg(long, hide = true)]
    pub models_memory_margin: Option<String>,
    #[arg(long, hide = true)]
    pub sleep_idle_seconds: Option<String>,
    #[arg(long, hide = true)]
    pub api_key_file: Option<String>,
    #[arg(long, hide = true)]
    pub no_webui: bool,
}

#[derive(Clone, Default)]
struct AppState {
    ready: Arc<AtomicBool>,
    models: Arc<std::sync::Mutex<ModelState>>,
    load_delay: Duration,
    /// Streamed replies the client dropped before the end (cancel tests).
    cancelled: Arc<AtomicUsize>,
    /// Chat and embedding requests received, so a cancel test can wait until one has arrived.
    started: Arc<AtomicUsize>,
}

/// Runs the mock engine until the process is killed (or crashes on purpose).
pub async fn run(args: Args) -> std::io::Result<()> {
    let addr = SocketAddr::from(([127, 0, 0, 1], args.port));
    let delay = Duration::from_millis(args.startup_delay_ms);
    let state = AppState {
        load_delay: Duration::from_millis(args.load_delay_ms),
        ..AppState::default()
    };

    let listener = match args.startup_mode {
        StartupMode::DelayedListener => {
            tokio::time::sleep(delay).await;
            state.ready.store(true, Ordering::SeqCst);
            TcpListener::bind(addr).await?
        }
        StartupMode::Http503 => {
            let listener = TcpListener::bind(addr).await?;
            let ready = state.ready.clone();
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                ready.store(true, Ordering::SeqCst);
            });
            listener
        }
    };
    eprintln!("mock-engine: listening on http://{addr}");

    if let Some(secs) = args.crash_after_secs {
        let ready = state.ready.clone();
        tokio::spawn(async move {
            while !ready.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            tokio::time::sleep(Duration::from_secs(secs)).await;
            eprintln!("mock-engine: simulated crash");
            std::process::exit(1);
        });
    }

    serve(listener, state).await
}

/// Serves the mock API on an already bound listener; `ready` is the initial health state.
pub async fn serve_ready(listener: TcpListener, ready: bool) -> std::io::Result<()> {
    serve_with(listener, ready, Duration::ZERO).await
}

/// Like [`serve_ready`], with a model load time (see `Args::load_delay_ms`).
pub async fn serve_with(
    listener: TcpListener,
    ready: bool,
    load_delay: Duration,
) -> std::io::Result<()> {
    let state = AppState {
        load_delay,
        ..AppState::default()
    };
    state.ready.store(ready, Ordering::SeqCst);
    serve(listener, state).await
}

async fn serve(listener: TcpListener, state: AppState) -> std::io::Result<()> {
    let app = Router::new()
        .route("/health", get(health))
        .route("/v1/health", get(health))
        .route("/v1/models", get(models))
        .route("/models", get(models))
        .route("/models/load", post(load))
        .route("/models/unload", post(unload))
        .route("/props", get(models::props))
        .route("/v1/chat/completions", post(chat))
        .route("/v1/embeddings", post(embeddings::embeddings))
        .route("/mock/stats", get(stats))
        .with_state(state);
    axum::serve(listener, app).await
}

async fn health(State(state): State<AppState>) -> Response {
    if state.ready.load(Ordering::SeqCst) {
        Json(json!({"status": "ok"})).into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": {"code": 503, "message": "Loading model", "type": "unavailable_error"}})),
        )
            .into_response()
    }
}

/// Text of the last message, used as a trigger: `SLOW` streams 100 chunks 50 ms apart
/// (cancel tests); `LONG` streams 400 (20 s, longer than an MCP server's 5 s wait for
/// running calls after its caller disconnects); `COUNT` replies with the number of messages received (history tests);
/// `PARAMS` replies with the request fields other than messages, stream and model; `CUT`
/// ends with `finish_reason` "length", like an answer that hit its token limit.
fn last_message(body: &Value) -> &str {
    body.pointer("/messages")
        .and_then(Value::as_array)
        .and_then(|m| m.last())
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

async fn chat(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(MOCK_MODEL_ID)
        .to_owned();
    state.switch_to(&model).await;
    state.started.fetch_add(1, Ordering::SeqCst);
    let stream = body.get("stream").and_then(Value::as_bool).unwrap_or(false);
    let created = now_secs();
    let id = "chatcmpl-mock";
    let trigger = last_message(&body);
    let (words, delay): (Vec<String>, u64) = match trigger {
        "SLOW" => (vec!["tick ".to_owned(); 100], 50),
        "LONG" => (vec!["tick ".to_owned(); 400], 50),
        "COUNT" => {
            let n = body["messages"].as_array().map_or(0, Vec::len);
            (vec![format!("messages: {n}")], 0)
        }
        "PARAMS" => {
            // Everything except the conversation, so tests can see sampler settings.
            let mut params = body.as_object().cloned().unwrap_or_default();
            for key in ["messages", "stream", "model"] {
                params.remove(key);
            }
            (vec![Value::Object(params).to_string()], 0)
        }
        _ => (REPLY_WORDS.iter().map(|w| (*w).to_owned()).collect(), 0),
    };
    let (words, calls) = match tools::reply(&body) {
        Some(ToolReply::Calls(calls)) => (Vec::new(), calls),
        Some(ToolReply::Text(text)) => (vec![text], Vec::new()),
        None => (words, Vec::new()),
    };
    let finish = if trigger == "CUT" {
        "length"
    } else if calls.is_empty() {
        "stop"
    } else {
        "tool_calls"
    };

    if !stream {
        if delay > 0 {
            // Answer as slowly as the stream would; a client that gives up drops the guard.
            let mut guard = CancelGuard {
                cancelled: state.cancelled.clone(),
                finished: false,
            };
            tokio::time::sleep(Duration::from_millis(delay * words.len() as u64)).await;
            guard.disarm();
        }
        let content: String = words.concat();
        let mut message = json!({"role": "assistant", "content": content});
        if !calls.is_empty() {
            message["tool_calls"] = tools::calls_json(&calls);
        }
        return Json(json!({
            "choices": [{"finish_reason": finish, "index": 0, "message": message}],
            "created": created,
            "model": model,
            "system_fingerprint": "mock",
            "object": "chat.completion",
            "usage": {"completion_tokens": words.len(), "prompt_tokens": 1,
                      "total_tokens": words.len() + 1},
            "id": id
        }))
        .into_response();
    }

    let chunk = |delta: Value, finish: Value| {
        json!({
            "choices": [{"finish_reason": finish, "index": 0, "delta": delta}],
            "created": created, "id": id, "model": model,
            "system_fingerprint": "mock", "object": "chat.completion.chunk"
        })
    };
    let mut events =
        vec![chunk(json!({"role": "assistant", "content": null}), Value::Null).to_string()];
    events.extend(
        words
            .iter()
            .map(|word| chunk(json!({"content": word}), Value::Null).to_string()),
    );
    events.extend(
        tools::call_deltas(&calls)
            .into_iter()
            .map(|delta| chunk(delta, Value::Null).to_string()),
    );
    // The real engine puts `timings` on the last chunk (docs/ENVIRONMENT.md).
    let mut last = chunk(json!({}), json!(finish));
    last["timings"] = json!({"predicted_n": words.len(), "predicted_per_second": 123.5});
    events.push(last.to_string());
    events.push("[DONE]".to_owned());

    let guard = CancelGuard {
        cancelled: state.cancelled.clone(),
        finished: false,
    };
    let stream = futures_util::stream::unfold(
        (events.into_iter(), guard),
        move |(mut events, mut guard)| async move {
            let Some(data) = events.next() else {
                guard.disarm();
                return None;
            };
            if delay > 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            Some((
                Ok::<_, Infallible>(Event::default().data(data)),
                (events, guard),
            ))
        },
    );
    Sse::new(stream).into_response()
}

/// Counts a streamed reply as cancelled when axum drops it before the end, which happens
/// when the client closes the connection.
struct CancelGuard {
    cancelled: Arc<AtomicUsize>,
    finished: bool,
}

impl CancelGuard {
    /// The whole reply was sent; dropping the guard now counts nothing.
    fn disarm(&mut self) {
        self.finished = true;
    }
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.cancelled.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// `GET /mock/stats`: test-only counters.
async fn stats(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "cancelled": state.cancelled.load(Ordering::SeqCst),
        "started": state.started.load(Ordering::SeqCst),
    }))
}

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests;
