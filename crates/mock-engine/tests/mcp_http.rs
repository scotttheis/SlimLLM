//! The HTTP mock MCP server (`mock_engine::mcp_http`): legacy sessions, modern headers.

use mock_engine::mcp::Era;
use mock_engine::mcp_http::router;
use reqwest::{Client, RequestBuilder, Response};
use serde_json::{Value, json};
use tokio::net::TcpListener;

const MODERN: &str = "2026-07-28";

async fn serve(era: Era) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(era)).await });
    url
}

fn post(url: &str, method: &str, params: Value) -> RequestBuilder {
    Client::new()
        .post(url)
        .header("accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
}

fn params(version: &str, mut extra: Value) -> Value {
    extra["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    extra
}

fn modern(url: &str, method: &str, extra: Value) -> RequestBuilder {
    post(url, method, params(MODERN, extra))
        .header("MCP-Protocol-Version", MODERN)
        .header("Mcp-Method", method)
}

async fn body(response: Response, status: u16) -> Value {
    assert_eq!(response.status().as_u16(), status);
    assert_eq!(response.headers()["content-type"], "application/json");
    response.json().await.unwrap()
}

async fn missing_session(request: RequestBuilder) {
    let response = request.send().await.unwrap();
    assert_eq!(response.status().as_u16(), 400);
    let kind = response.headers()["content-type"].to_str().unwrap();
    assert!(kind.starts_with("text/plain"), "{kind}");
    assert_eq!(response.text().await.unwrap(), "missing session");
}

/// `initialize`, the `initialized` notification, then `tools/list` in the session.
async fn legacy_flow(url: &str) {
    let version = json!({"protocolVersion": "2025-11-25", "capabilities": {}});
    let response = post(url, "initialize", version).send().await.unwrap();
    let session = response.headers()["mcp-session-id"].clone();
    let init = body(response, 200).await;
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");

    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let response = Client::new().post(url).json(&note).send().await.unwrap();
    assert_eq!(response.status().as_u16(), 202);

    let request = post(url, "tools/list", json!({})).header("mcp-session-id", session);
    let list = body(request.send().await.unwrap(), 200).await;
    assert_eq!(list["result"]["tools"][0]["name"], "echo");
    assert!(list["result"].get("resultType").is_none());
}

async fn modern_flow(url: &str) {
    let request = modern(url, "server/discover", json!({}));
    let response = request.send().await.unwrap();
    assert!(response.headers().get("mcp-session-id").is_none());
    let found = body(response, 200).await;
    assert_eq!(found["result"]["supportedVersions"][0], MODERN);

    let call = json!({"name": "echo", "arguments": {"text": "hi"}});
    let request = modern(url, "tools/call", call);
    let called = body(request.send().await.unwrap(), 200).await;
    assert_eq!(called["result"]["content"][0]["text"], "hi");
    assert_eq!(called["result"]["resultType"], "complete");
}

#[tokio::test]
async fn legacy_needs_a_session() {
    let url = serve(Era::Legacy).await;
    legacy_flow(&url).await;
    missing_session(post(&url, "tools/list", json!({}))).await;
    missing_session(post(&url, "tools/list", json!({})).header("mcp-session-id", "nope")).await;
    missing_session(post(&url, "server/discover", json!({}))).await;
    let get = Client::new().get(&url).send().await.unwrap();
    assert_eq!(get.status().as_u16(), 405);
}

#[tokio::test]
async fn modern_is_stateless_and_checks_headers() {
    let url = serve(Era::Modern).await;
    modern_flow(&url).await;

    let no_method =
        post(&url, "tools/list", params(MODERN, json!({}))).header("MCP-Protocol-Version", MODERN);
    let no_version =
        post(&url, "tools/list", params(MODERN, json!({}))).header("Mcp-Method", "tools/list");
    let wrong_method = post(&url, "tools/list", params(MODERN, json!({})))
        .header("MCP-Protocol-Version", MODERN)
        .header("Mcp-Method", "tools/call");
    let wrong_version = post(&url, "tools/list", params("1900-01-01", json!({})))
        .header("MCP-Protocol-Version", MODERN)
        .header("Mcp-Method", "tools/list");
    for request in [no_method, no_version, wrong_method, wrong_version] {
        let refused = body(request.send().await.unwrap(), 400).await;
        assert_eq!(refused["error"]["code"], -32020);
    }

    let old = post(&url, "tools/list", params("1900-01-01", json!({})))
        .header("MCP-Protocol-Version", "1900-01-01")
        .header("Mcp-Method", "tools/list");
    let refused = body(old.send().await.unwrap(), 400).await;
    assert_eq!(refused["error"]["code"], -32022);
    assert_eq!(refused["error"]["data"]["supported"][0], MODERN);
}

#[tokio::test]
async fn dual_serves_both() {
    let url = serve(Era::Dual).await;
    modern_flow(&url).await;
    legacy_flow(&url).await;
    missing_session(post(&url, "tools/list", json!({}))).await;
}
