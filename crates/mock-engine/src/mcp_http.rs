//! The mock MCP server over streamable HTTP (`POST /mcp`), for client tests: legacy
//! (2025-11-25, sessions), modern (2026-07-28, stateless, checked headers) or both.
//! Answers are plain JSON, never SSE, so there is no `subscriptions/listen` here.

use std::collections::HashSet;
use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::mcp::{Out, Tools};
use crate::mcp_era::{self, Era};

const SESSION_HEADER: &str = "mcp-session-id";
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";

struct Server {
    era: Era,
    tools: Tools,
    /// Legacy session ids handed out by `initialize`.
    sessions: Mutex<HashSet<String>>,
}

/// The router serving `POST /mcp` the way `era` says (other verbs get 405).
pub fn router(era: Era) -> Router {
    let server = Arc::new(Server {
        era,
        tools: Tools::new(false, None),
        sessions: Mutex::default(),
    });
    Router::new()
        .route("/mcp", post(receive))
        .with_state(server)
}

async fn receive(
    State(server): State<Arc<Server>>,
    headers: HeaderMap,
    Json(message): Json<Value>,
) -> Response {
    let method = message["method"].as_str().unwrap_or("");
    // Notifications, and responses to requests (which this server never sends).
    let Some(id) = message.get("id").filter(|_| !method.is_empty()) else {
        return StatusCode::ACCEPTED.into_response();
    };
    let params = &message["params"];
    let modern = mcp_era::is_modern(server.era, params);
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());

    if modern {
        let version = header("mcp-protocol-version");
        // A body without a version is left to `respond`, which names what is missing.
        let body_version = params["_meta"][VERSION_KEY].as_str();
        if version.is_none()
            || body_version.is_some_and(|body| version != Some(body))
            || header("mcp-method") != Some(method)
        {
            let text = "Header mismatch: MCP-Protocol-Version or Mcp-Method";
            return answer(
                StatusCode::BAD_REQUEST,
                id,
                Err((-32020, text.into(), None)),
            );
        }
    } else if method != "initialize" {
        let known = match header(SESSION_HEADER) {
            Some(session) => server.sessions.lock().await.contains(session),
            None => false,
        };
        if !known {
            return (StatusCode::BAD_REQUEST, "missing session").into_response();
        }
    }

    // Progress and list-change notifications have no stream to go to.
    let out: Out = Arc::new(Mutex::new(Box::pin(tokio::io::sink())));
    let reply = mcp_era::respond(server.era, method, params, &out, &server.tools).await;
    let status = match reply {
        Err((-32022, _, _)) => StatusCode::BAD_REQUEST,
        _ => StatusCode::OK,
    };
    let starts_session = !modern && method == "initialize" && reply.is_ok();
    let mut response = answer(status, id, reply);
    if starts_session {
        let mut sessions = server.sessions.lock().await;
        let session = format!("mock-session-{}", sessions.len() + 1);
        if let Ok(value) = session.parse() {
            response.headers_mut().insert(SESSION_HEADER, value);
            sessions.insert(session);
        }
    }
    response
}

/// One JSON-RPC answer as `application/json`.
fn answer(status: StatusCode, id: &Value, reply: crate::mcp::Reply) -> Response {
    let body = match reply {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message, data)) => {
            let mut error = json!({"code": code, "message": message});
            if let Some(data) = data {
                error["data"] = data;
            }
            json!({"jsonrpc": "2.0", "id": id, "error": error})
        }
    };
    (status, Json(body)).into_response()
}
