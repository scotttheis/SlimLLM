//! `slimllm mcp --http` serves both MCP eras (task 22.7): 2026-07-28 requests without
//! sessions and 2025-11-25 sessions, with API keys and per-key grants applied to both.
//! The tests send raw HTTP, so nothing here depends on what `rmcp`'s client would send.

use std::collections::BTreeMap;

use reqwest::StatusCode;
use serde_json::{Value, json};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::keys::create_key;
use slimllm_core::paths::AppPaths;
use slimllm_mcp::http::{router, router_with_key_file};
use slimllm_mcp::{ServerContext, SlimServer};

const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";
const ACCEPT: &str = "application/json, text/event-stream";

fn server(tmp: &std::path::Path, config: Config) -> SlimServer {
    let models = tmp.join("models");
    std::fs::create_dir_all(&models).unwrap();
    let paths = AppPaths::from_roots(tmp.join("config"), tmp.join("data"), Some(models));
    SlimServer::new(ServerContext {
        config,
        config_path: None,
        paths,
        client: ClientSettings {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            model: None,
        },
        exe: "x".into(),
    })
    .unwrap()
}

async fn serve_router(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// A keyed server. `a` is granted `list_models`, `b` also `engine_status`, and `greedy`
/// also the tools no remote key may have.
struct Remote {
    _tmp: tempfile::TempDir,
    url: String,
    a: String,
    b: String,
    greedy: String,
}

async fn remote() -> Remote {
    let tmp = tempfile::tempdir().unwrap();
    let key_file = tmp.path().join("api_keys.txt");
    let key = |name: &str| create_key(&key_file, name, "2026-12-13").unwrap();
    let (a, b, greedy) = (key("a"), key("b"), key("greedy"));
    let grant = |name: &str, tools: &[&str]| {
        let tools = tools.iter().map(|t| (*t).to_owned()).collect();
        (name.to_owned(), tools)
    };
    let grants: BTreeMap<String, Vec<String>> = [
        grant("a", &["list_models"]),
        grant("b", &["list_models", "engine_status"]),
        grant(
            "greedy",
            &[
                "list_models",
                "open_cli",
                "create_api_key",
                "revoke_api_key",
            ],
        ),
    ]
    .into();
    let mut config = Config::default();
    config.mcp_server.grants = grants.clone();
    let server = server(tmp.path(), config);
    let url = serve_router(router_with_key_file(server, key_file.clone(), grants)).await;
    Remote {
        _tmp: tmp,
        url,
        a,
        b,
        greedy,
    }
}

fn modern_body(method: &str, mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientInfo": {"name": "era-test", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
}

/// A 2026-07-28 request with every header the revision requires.
fn modern(url: &str, key: Option<&str>, method: &str, params: Value) -> reqwest::RequestBuilder {
    let name = params["name"].as_str().map(str::to_owned);
    let mut request = reqwest::Client::new()
        .post(url)
        .header("accept", ACCEPT)
        .header("mcp-protocol-version", MODERN)
        .header("mcp-method", method)
        .json(&modern_body(method, params));
    if let Some(name) = name {
        request = request.header("mcp-name", name);
    }
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    request
}

/// The JSON-RPC answer, sent as plain JSON or as the SSE `data:` line that has one.
async fn answer(response: reqwest::Response) -> Value {
    let text = response.text().await.unwrap();
    serde_json::from_str(&text).unwrap_or_else(|_| {
        text.lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .find_map(|data| serde_json::from_str(data.trim()).ok())
            .unwrap_or_else(|| panic!("no JSON-RPC answer in {text:?}"))
    })
}

async fn modern_ok(url: &str, key: Option<&str>, method: &str, params: Value) -> Value {
    let response = modern(url, key, method, params).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{method}");
    assert!(response.headers().get("mcp-session-id").is_none());
    answer(response).await
}

fn names(answer: &Value) -> Vec<&str> {
    let tools = answer["result"]["tools"].as_array().expect("a tool list");
    tools.iter().map(|t| t["name"].as_str().unwrap()).collect()
}

fn legacy(url: &str, key: &str, session: Option<&str>, body: Value) -> reqwest::RequestBuilder {
    let request = reqwest::Client::new()
        .post(url)
        .bearer_auth(key)
        .header("accept", ACCEPT)
        .json(&body);
    match session {
        Some(session) => request
            .header("mcp-session-id", session)
            .header("mcp-protocol-version", LEGACY),
        None => request,
    }
}

/// The 2025-11-25 handshake; returns the session id.
async fn legacy_session(url: &str, key: &str) -> String {
    let initialize = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": LEGACY, "capabilities": {},
        "clientInfo": {"name": "era-test", "version": "1"},
    }});
    let response = legacy(url, key, None, initialize).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let session = response.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(answer(response).await["result"]["protocolVersion"], LEGACY);
    let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let response = legacy(url, key, Some(&session), ready)
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    session
}

async fn legacy_request(url: &str, key: &str, session: &str, method: &str, params: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": 2, "method": method, "params": params});
    let response = legacy(url, key, Some(session), body).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{method}");
    answer(response).await
}

#[tokio::test]
async fn modern_discover_needs_no_session() {
    let remote = remote().await;
    // `modern_ok` also checks that no session id comes back.
    let answer = modern_ok(&remote.url, Some(&remote.b), "server/discover", json!({})).await;
    let versions = answer["result"]["supportedVersions"].as_array().unwrap();
    assert!(versions.contains(&json!(MODERN)), "{answer}");
    assert!(versions.contains(&json!(LEGACY)), "{answer}");
}

#[tokio::test]
async fn modern_tool_list_follows_the_key_grant() {
    let remote = remote().await;
    for (key, expected) in [
        (&remote.a, vec!["list_models"]),
        (&remote.b, vec!["engine_status", "list_models"]),
        (&remote.greedy, vec!["list_models"]),
    ] {
        let answer = modern_ok(&remote.url, Some(key), "tools/list", json!({})).await;
        assert_eq!(names(&answer), expected, "{answer}");
    }
}

#[tokio::test]
async fn modern_tool_call_follows_the_key_grant() {
    let remote = remote().await;
    let call = json!({"name": "engine_status", "arguments": {}});

    let session = legacy_session(&remote.url, &remote.a).await;
    let old = legacy_request(&remote.url, &remote.a, &session, "tools/call", call.clone()).await;
    let response = modern(&remote.url, Some(&remote.a), "tools/call", call.clone())
        .send()
        .await
        .unwrap();
    let new = answer(response).await;
    assert!(new.get("result").is_none(), "{new}");
    assert_eq!(new["error"], old["error"], "{new}");
    assert!(
        new["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not granted"),
        "{new}"
    );

    let allowed = modern_ok(&remote.url, Some(&remote.b), "tools/call", call).await;
    assert!(allowed.get("error").is_none(), "{allowed}");
    assert_ne!(allowed["result"]["isError"], true, "{allowed}");
    assert!(allowed["result"]["content"].is_array(), "{allowed}");
}

#[tokio::test]
async fn modern_resources_are_empty_for_a_key() {
    let remote = remote().await;
    let answer = modern_ok(&remote.url, Some(&remote.b), "resources/list", json!({})).await;
    assert_eq!(answer["result"]["resources"], json!([]), "{answer}");
}

#[tokio::test]
async fn modern_requests_need_a_right_key() {
    let remote = remote().await;
    for key in [None, Some("sl-wrong")] {
        for method in ["server/discover", "tools/list"] {
            let response = modern(&remote.url, key, method, json!({}))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{key:?}");
        }
    }
}

#[tokio::test]
async fn modern_request_without_method_header_is_refused() {
    let remote = remote().await;
    let response = reqwest::Client::new()
        .post(&remote.url)
        .bearer_auth(&remote.a)
        .header("accept", ACCEPT)
        .header("mcp-protocol-version", MODERN)
        .json(&modern_body("tools/list", json!({})))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn legacy_session_stays_bound_to_its_key() {
    let remote = remote().await;
    let session = legacy_session(&remote.url, &remote.a).await;
    let tools = legacy_request(&remote.url, &remote.a, &session, "tools/list", json!({})).await;
    assert_eq!(names(&tools), ["list_models"]);

    let list = json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": {}});
    let takeover = legacy(&remote.url, &remote.b, Some(&session), list)
        .send()
        .await
        .unwrap();
    assert_eq!(takeover.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn keyless_loopback_server_answers_modern_requests() {
    let tmp = tempfile::tempdir().unwrap();
    let url = serve_router(router(server(tmp.path(), Config::default()), None)).await;
    let answer = modern_ok(&url, None, "tools/list", json!({})).await;
    let names = names(&answer);
    assert!(names.contains(&"list_models"), "{names:?}");
    assert!(!names.contains(&"open_cli"), "{names:?}");
}
