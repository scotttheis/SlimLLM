//! `slimllm mcp --http`: the same MCP server over Streamable HTTP at `/mcp` (task 6.5).
//! Loopback only by default. A non-loopback address follows the project plan Rule 13: it needs
//! `[engine] allow_remote = true` and at least one key in the API key file, and every
//! request must carry `Authorization: Bearer <key>`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use rmcp::transport::StreamableHttpServerConfig;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::tower::StreamableHttpService;
use slimllm_core::engine::is_loopback_host;
use slimllm_core::{Error, Result};

use crate::SlimServer;
use crate::auth::{AuthorizedKey, KeyPolicy};
use crate::game_chat::{self, GameChatState};

/// Default port of `slimllm mcp --http` (the engine uses 8080).
pub const DEFAULT_HTTP_PORT: u16 = 8091;

pub struct HttpOptions {
    pub host: String,
    pub port: u16,
    /// `[engine] allow_remote`.
    pub allow_remote: bool,
    /// Keys from the API key file; required for a non-loopback host.
    pub keys: Vec<String>,
    /// Current API key file, re-read on every remote request so revocation takes effect.
    pub key_file: PathBuf,
    /// Per-key tool grants from `[mcp_server.grants]`.
    pub grants: BTreeMap<String, Vec<String>>,
}

/// Checks Rule 13 and returns the keys to require (`None` on loopback).
pub fn access_keys(options: &HttpOptions) -> Result<Option<Arc<Vec<String>>>> {
    if is_loopback_host(&options.host) {
        return Ok(None);
    }
    if !options.allow_remote {
        return Err(Error::Message(format!(
            "refusing to serve MCP on '{}': set [engine] allow_remote = true and create a key \
             with `slimllm token create` first (or use 127.0.0.1)",
            options.host
        )));
    }
    if options.keys.is_empty() {
        return Err(Error::Message(
            "refusing remote MCP access without an API key; run `slimllm token create --name <name>`"
                .into(),
        ));
    }
    Ok(Some(Arc::new(options.keys.clone())))
}

/// Serves until Ctrl-C. `ready` is called with the bound address once listening.
pub async fn serve_http(
    server: SlimServer,
    options: HttpOptions,
    ready: impl FnOnce(std::net::SocketAddr),
) -> Result<()> {
    let keys = access_keys(&options)?;
    let app = match keys {
        None => router(server, None),
        Some(_) => router_with_key_file(server, options.key_file, options.grants),
    };
    let listener = tokio::net::TcpListener::bind((options.host.as_str(), options.port))
        .await
        .map_err(|error| {
            Error::Message(format!(
                "cannot listen on {}:{}: {error}",
                options.host, options.port
            ))
        })?;
    let address = listener
        .local_addr()
        .map_err(|error| Error::Message(error.to_string()))?;
    ready(address);
    tokio::select! {
        result = axum::serve(listener, app) => {
            result.map_err(|error| Error::Message(format!("MCP HTTP server failed: {error}")))
        }
        _ = tokio::signal::ctrl_c() => Ok(()),
    }
}

/// The `/mcp` route. With `keys` (remote mode) every request needs one of them as a bearer
/// token, and the `Host` check is off: it guards key-less loopback servers against DNS
/// rebinding, while remote clients use whatever name reaches this computer.
pub fn router(server: SlimServer, keys: Option<Arc<Vec<String>>>) -> axum::Router {
    let policy = keys.map(KeyPolicy::from_static);
    router_with_policy(server, policy)
}

/// Builds HTTP routes using named key grants and the live API key file.
pub fn router_with_key_file(
    server: SlimServer,
    key_file: PathBuf,
    grants: BTreeMap<String, Vec<String>>,
) -> axum::Router {
    router_with_policy(server, Some(KeyPolicy::from_file(key_file, grants)))
}

fn router_with_policy(server: SlimServer, policy: Option<KeyPolicy>) -> axum::Router {
    // No browser should talk to this server: reject any request with an Origin.
    let mut config = StreamableHttpServerConfig::default().enforce_origin_validation();
    if policy.is_some() {
        config = config.disable_allowed_hosts();
    }
    let mcp_server = server.clone();
    let service = StreamableHttpService::new(
        move || Ok(mcp_server.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    let state = GameChatState::new(server.clone());
    let app = axum::Router::new()
        .route(
            "/v1/chat/completions",
            post(game_chat::complete).layer(DefaultBodyLimit::max(game_chat::MAX_REQUEST_BYTES)),
        )
        .nest_service("/mcp", service)
        .with_state(state)
        .layer(middleware::from_fn(reject_origin));
    match policy {
        None => app,
        Some(policy) => app.layer(middleware::from_fn(move |request: Request, next: Next| {
            let policy = policy.clone();
            async move { check_key(&policy, request, next).await }
        })),
    }
}

async fn check_key(policy: &KeyPolicy, mut request: Request, next: Next) -> Response {
    if request.headers().contains_key(header::ORIGIN) {
        return (
            StatusCode::FORBIDDEN,
            "browser-origin requests are refused\n",
        )
            .into_response();
    }
    let given = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim);
    let Some(given) = given else {
        return (StatusCode::UNAUTHORIZED, "missing or wrong API key\n").into_response();
    };
    let key = match policy.authenticate(given) {
        Ok(Some(key)) => key,
        Ok(None) => {
            return (StatusCode::UNAUTHORIZED, "missing or wrong API key\n").into_response();
        }
        Err(error) => {
            tracing::warn!(%error, "could not check remote MCP API key");
            return (StatusCode::UNAUTHORIZED, "missing or wrong API key\n").into_response();
        }
    };

    let mcp_session = request
        .uri()
        .path()
        .starts_with("/mcp")
        .then(|| request.headers().get("mcp-session-id"))
        .flatten()
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    if let Some(session_id) = &mcp_session
        && !policy.session_matches(session_id, &key.principal)
    {
        return (
            StatusCode::FORBIDDEN,
            "MCP session is not bound to this API key\n",
        )
            .into_response();
    }

    let method = request.method().clone();
    request.extensions_mut().insert(key.clone());
    let mut response = next.run(request).await;
    if method == axum::http::Method::DELETE {
        if let Some(session_id) = mcp_session {
            policy.remove_session(&session_id, &key.principal);
        }
    } else if mcp_session.is_none()
        && response.status().is_success()
        && let Some(session_id) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
        && !policy.bind_session(session_id, key.principal)
    {
        response = (StatusCode::FORBIDDEN, "MCP session is already bound\n").into_response();
    }
    response
}

async fn reject_origin(request: Request, next: Next) -> Response {
    if request.headers().contains_key(header::ORIGIN) {
        return (
            StatusCode::FORBIDDEN,
            "browser-origin requests are refused\n",
        )
            .into_response();
    }
    next.run(request).await
}

/// Tools that only the person at this computer may use; refused and not listed over HTTP.
pub(crate) const LOCAL_ONLY_TOOLS: [&str; 6] = [
    "open_cli",
    "set_chat_tools",
    "open_link",
    "window_voice",
    "answer_popup",
    "set_install_folder",
];

/// Never for a remote key, whatever its grant: a key that could make keys could name a new
/// one after a key with a bigger grant, or revoke the others (14.3).
pub(crate) const NOT_FOR_REMOTE_KEYS: [&str; 2] = ["create_api_key", "revoke_api_key"];

/// True when the request came in over HTTP (rmcp attaches the HTTP request parts), keyed
/// or not; false over stdio.
pub(crate) fn over_http(extensions: &rmcp::model::Extensions) -> bool {
    extensions.get::<axum::http::request::Parts>().is_some()
}

/// Gets the remote principal carried through rmcp's HTTP request-parts extension.
pub(crate) fn authorized_key(extensions: &rmcp::model::Extensions) -> Option<&AuthorizedKey> {
    let parts = extensions.get::<axum::http::request::Parts>()?;
    parts.extensions.get::<AuthorizedKey>()
}
