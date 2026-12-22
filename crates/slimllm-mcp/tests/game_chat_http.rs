//! OpenAI-compatible chat with named, configured MCP grants.

use std::io::Write as _;

use serde_json::{Value, json};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::keys::create_key;
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use slimllm_core::paths::AppPaths;
use slimllm_mcp::http::router_with_key_file;
use slimllm_mcp::{ServerContext, SlimServer};

fn entry() -> McpServerEntry {
    McpServerEntry {
        name: "ok".into(),
        transport: McpTransport::Stdio,
        command: Some(mock_engine::binaries::mock_mcp().display().to_string()),
        args: Vec::new(),
        env: Default::default(),
        cwd: None,
        url: None,
        headers: Default::default(),
        enabled: true,
        tools_allow: None,
        tools_deny: Vec::new(),
        auto_approve: vec!["echo".into()],
        timeout_secs: 15,
        sampling: false,
        elicitation: false,
        roots: Vec::new(),
        log_level: None,
        protocol: Default::default(),
    }
}

async fn serve(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

async fn chat(url: &str, key: &str, message: &str) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{url}/v1/chat/completions"))
        .bearer_auth(key)
        .json(&json!({
            "model": "mock-model",
            "messages": [{"role": "user", "content": message}],
            "use_mcp_tools": true
        }))
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn game_chat_executes_only_granted_auto_approved_tools() {
    let engine_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let engine_url = format!("http://{}", engine_listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(engine_listener, true));

    let tmp = tempfile::tempdir().unwrap();
    let key_file = tmp.path().join("api_keys.txt");
    let game_key = create_key(&key_file, "game-pc", "2026-11-18").unwrap();
    let limited_key = create_key(&key_file, "limited-game", "2026-11-18").unwrap();
    let unnamed_key = "legacy-unnamed-test-key";
    std::fs::OpenOptions::new()
        .append(true)
        .open(&key_file)
        .unwrap()
        .write_all(format!("{unnamed_key}\n").as_bytes())
        .unwrap();
    let mut config = Config::default();
    config.mcp.push(entry());
    config.mcp_server.grants = [
        (
            "game-pc".to_owned(),
            vec!["ok__echo".to_owned(), "ok__add".to_owned()],
        ),
        ("limited-game".to_owned(), Vec::new()),
    ]
    .into();
    let paths = AppPaths::from_roots(tmp.path().join("config"), tmp.path().join("data"), None);
    let server = SlimServer::new(ServerContext {
        config: config.clone(),
        config_path: None,
        paths,
        client: ClientSettings {
            base_url: engine_url,
            api_key: None,
            model: None,
        },
        exe: "slimllm-not-used-in-this-test".into(),
    })
    .unwrap();
    let app = router_with_key_file(server, key_file, config.mcp_server.grants);
    let url = serve(app).await;

    let response = chat(&url, &game_key, r#"CALL ok__echo {"text":"tool ran"}"#).await;
    assert!(
        response.status().is_success(),
        "{}",
        response.text().await.unwrap()
    );
    let body: Value = response.json().await.unwrap();
    let answer = body["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(answer.contains("tool ran"), "{body}");
    assert_eq!(body["object"], "chat.completion");

    // The key grants `add`, but the configured MCP entry does not auto-approve it.
    // Unattended game chat denies it and returns that denial to the model.
    let response = chat(&url, &game_key, r#"CALL ok__add {"a":2,"b":2}"#).await;
    assert!(
        response.status().is_success(),
        "{}",
        response.text().await.unwrap()
    );
    let body: Value = response.json().await.unwrap();
    let answer = body["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(answer.contains("switched off"), "{body}");
    assert!(!answer.contains("Tool result: 4"), "{body}");

    // A valid key with no grant still gets ordinary chat, but no MCP tool schema is sent
    // to the model, so the scripted tool-call request cannot reach the mock MCP server.
    let response = chat(
        &url,
        &limited_key,
        r#"CALL ok__echo {"text":"must not run"}"#,
    )
    .await;
    assert!(
        response.status().is_success(),
        "{}",
        response.text().await.unwrap()
    );
    let body: Value = response.json().await.unwrap();
    let answer = body["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(!answer.contains("must not run"), "{body}");
    assert!(!answer.contains("Tool result"), "{body}");

    // Hand-added keys have no name to grant and must also receive no configured MCP tools.
    let response = chat(
        &url,
        unnamed_key,
        r#"CALL ok__echo {"text":"unnamed key must not run"}"#,
    )
    .await;
    assert!(
        response.status().is_success(),
        "{}",
        response.text().await.unwrap()
    );
    let body: Value = response.json().await.unwrap();
    let answer = body["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(!answer.contains("unnamed key must not run"), "{body}");
    assert!(!answer.contains("Tool result"), "{body}");

    let stream = reqwest::Client::new()
        .post(format!("{url}/v1/chat/completions"))
        .bearer_auth(&game_key)
        .json(&json!({
            "model": "mock-model", "messages": [{"role":"user","content":"hello"}],
            "stream": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), reqwest::StatusCode::BAD_REQUEST);

    let browser_origin = reqwest::Client::new()
        .post(format!("{url}/v1/chat/completions"))
        .bearer_auth(&game_key)
        .header("origin", "https://untrusted.example")
        .json(&json!({
            "model": "mock-model", "messages": [{"role":"user","content":"hello"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(browser_origin.status(), reqwest::StatusCode::FORBIDDEN);

    let oversized = reqwest::Client::new()
        .post(format!("{url}/v1/chat/completions"))
        .bearer_auth(&game_key)
        .header("content-type", "application/json")
        .body(format!(
            "{{\"messages\":[{{\"role\":\"user\",\"content\":\"{}\"}}]}}",
            "x".repeat(1024 * 1024)
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(oversized.status(), reqwest::StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn game_chat_deadline_and_busy_limit_are_enforced_without_a_queue() {
    let engine_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let engine_url = format!("http://{}", engine_listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(engine_listener, true));

    let tmp = tempfile::tempdir().unwrap();
    let key_file = tmp.path().join("api_keys.txt");
    let key = create_key(&key_file, "busy-test", "2026-11-18").unwrap();
    let mut config = Config::default();
    config.mcp.push(entry());
    // 6 s with 20 s answers (LONG): long enough that both tool chats reach the engine under
    // load before the busy check, short enough that all three still time out (15.3).
    config.mcp_server.request_secs = 6;
    config.mcp_server.grants = [("busy-test".to_owned(), vec!["ok__echo".to_owned()])].into();
    let paths = AppPaths::from_roots(tmp.path().join("config"), tmp.path().join("data"), None);
    let server = SlimServer::new(ServerContext {
        config: config.clone(),
        config_path: None,
        paths,
        client: ClientSettings {
            base_url: engine_url.clone(),
            api_key: None,
            model: None,
        },
        exe: "slimllm-not-used-in-this-test".into(),
    })
    .unwrap();
    let url = serve(router_with_key_file(
        server,
        key_file,
        config.mcp_server.grants,
    ))
    .await;
    let client = reqwest::Client::new();
    let request = |message: &'static str| {
        let client = client.clone();
        let url = format!("{url}/v1/chat/completions");
        let key = key.clone();
        tokio::spawn(async move {
            client
                .post(url)
                .bearer_auth(key)
                .json(&json!({
                    "model": "mock-model",
                    "messages": [{"role": "user", "content": message}],
                    "use_mcp_tools": true
                }))
                .send()
                .await
                .unwrap()
        })
    };
    let first = request("LONG");
    let second = request("LONG");
    let plain_client = client.clone();
    let plain_url = format!("{url}/v1/chat/completions");
    let plain_key = key.clone();
    let plain = tokio::spawn(async move {
        plain_client
            .post(plain_url)
            .bearer_auth(plain_key)
            .json(&json!({
                "model": "mock-model",
                "messages": [{"role": "user", "content": "LONG"}]
            }))
            .send()
            .await
            .unwrap()
    });
    // Both tool chats hold their slot once they reach the engine (with the plain chat: 3
    // requests). A fixed 100 ms wait let the busy probe win a slot under load.
    let stats = format!("{engine_url}/mock/stats");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let seen: Value = client
            .get(&stats)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if seen["started"].as_u64() >= Some(3) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "chats did not reach the engine: {seen}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let busy = chat(&url, &key, "SLOW").await;
    assert_eq!(busy.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        first.await.unwrap().status(),
        reqwest::StatusCode::GATEWAY_TIMEOUT
    );
    assert_eq!(
        second.await.unwrap().status(),
        reqwest::StatusCode::GATEWAY_TIMEOUT
    );
    assert_eq!(
        plain.await.unwrap().status(),
        reqwest::StatusCode::GATEWAY_TIMEOUT
    );
}

#[tokio::test]
async fn game_chat_passes_on_why_the_answer_ended_and_its_usage() {
    let engine_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let engine_url = format!("http://{}", engine_listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(engine_listener, true));

    let tmp = tempfile::tempdir().unwrap();
    let key_file = tmp.path().join("api_keys.txt");
    let key = create_key(&key_file, "game-pc", "2026-12-07").unwrap();
    let config = Config::default();
    let paths = AppPaths::from_roots(tmp.path().join("config"), tmp.path().join("data"), None);
    let server = SlimServer::new(ServerContext {
        config: config.clone(),
        config_path: None,
        paths,
        client: ClientSettings {
            base_url: engine_url,
            api_key: None,
            model: None,
        },
        exe: "slimllm-not-used-in-this-test".into(),
    })
    .unwrap();
    let url = serve(router_with_key_file(
        server,
        key_file,
        config.mcp_server.grants,
    ))
    .await;

    let body: Value = reqwest::Client::new()
        .post(format!("{url}/v1/chat/completions"))
        .bearer_auth(&key)
        .json(&json!({"model": "mock-model", "messages": [{"role": "user", "content": "CUT"}]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["choices"][0]["finish_reason"], "length", "{body}");
    assert!(
        body["usage"]["completion_tokens"].as_u64() > Some(0),
        "{body}"
    );
}
