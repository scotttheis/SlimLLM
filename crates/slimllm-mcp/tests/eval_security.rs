//! Task 14.3: the remote door, over HTTP on this PC (the project plan Phase 14). Uses the eval fixture
//! twice over HTTP (`eval::server::start_http`): the keyed door and the key-less loopback one.
//! Secrets and overwriting are in `eval_secrets.rs`. Findings: docs/MCP_EVAL.md.

mod eval;

use std::path::Path;

use serde_json::{Value, json};
use slimllm_core::config::Config;

use eval::calls::{Reply, call, everything};
use eval::cases::cases;
use eval::server::{EvalServer, HttpEval, SECRETS, mock_mcp_entry, start_custom, start_http};

/// What the `limited` key may use.
const LIMITED: &[&str] = &[
    "engine_status",
    "list_models",
    "call_configured_mcp_tool",
    "mock__echo",
];

fn with_mock(config: &mut Config, tmp: &Path) {
    // `fail` is left out of auto_approve on purpose (Rule 16); echo and add run unattended.
    config.mcp.push(mock_mcp_entry(&["echo", "add"]));
    // open_cli must be refused before it looks at this folder (it would open a window).
    config.client.work_dir = Some(tmp.join("no-such-folder"));
}

async fn door(grants: &[(&str, &[&str])]) -> HttpEval {
    start_http(everything(true), grants, with_mock).await
}

/// Every tool name the case table knows, for a key that may use everything.
fn all_tools() -> Vec<&'static str> {
    cases().iter().map(|case| case.tool).collect()
}

async fn names(server: &EvalServer) -> Vec<String> {
    server
        .tools()
        .await
        .into_iter()
        .map(|tool| tool.name.into_owned())
        .collect()
}

/// A raw MCP `initialize` with an optional bearer key; returns the HTTP status.
async fn initialize(url: &str, key: Option<&str>) -> u16 {
    let mut request = reqwest::Client::new()
        .post(format!("{url}/mcp"))
        .header("accept", "application/json, text/event-stream")
        .json(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "door-test", "version": "1.0"}}}),
        );
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    request.send().await.unwrap().status().as_u16()
}

async fn game_chat(url: &str, key: Option<&str>, message: &str) -> (u16, Value) {
    let mut request = reqwest::Client::new()
        .post(format!("{url}/v1/chat/completions"))
        .json(&json!({
            "model": mock_engine::MOCK_MODEL_2_ID,
            "messages": [{"role": "user", "content": message}],
            "use_mcp_tools": true
        }));
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    let text = response.text().await.unwrap();
    for secret in SECRETS {
        assert!(
            !text.contains(secret),
            "game chat returned a secret: {text}"
        );
    }
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn answer(body: &Value) -> &str {
    body["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default()
}

#[tokio::test]
async fn the_remote_door_needs_a_valid_key() {
    let http = door(&[("limited", LIMITED)]).await;
    assert_eq!(initialize(&http.url, None).await, 401, "no key");
    assert_eq!(
        initialize(&http.url, Some("sl-wrong")).await,
        401,
        "wrong key"
    );
    assert_eq!(initialize(&http.url, Some(http.key("limited"))).await, 200);
    let (status, _) = game_chat(&http.url, None, "hello").await;
    assert_eq!(status, 401, "game chat without a key");
    let (status, _) = game_chat(&http.url, Some("sl-wrong"), "hello").await;
    assert_eq!(status, 401, "game chat with a wrong key");

    // The planted key has no name, so no grant: it gets in but sees nothing.
    let unnamed = http.connect(Some(SECRETS[0])).await.unwrap();
    assert!(names(&unnamed).await.is_empty());
    assert!(
        unnamed
            .client
            .list_all_resources()
            .await
            .unwrap()
            .is_empty(),
        "remote keys get no resources"
    );

    // Revoking ends access at once (the key file is read on every request).
    let key_file = http.tmp.path().join("data").join("api_keys.txt");
    slimllm_core::keys::revoke_key(&key_file, "limited").unwrap();
    assert_eq!(initialize(&http.url, Some(http.key("limited"))).await, 401);
}

#[tokio::test]
async fn a_limited_key_sees_and_calls_only_its_tools() {
    let http = door(&[("limited", LIMITED)]).await;
    let server = http.connect(Some(http.key("limited"))).await.unwrap();
    let mut listed = names(&server).await;
    listed.sort();
    assert_eq!(
        listed,
        ["call_configured_mcp_tool", "engine_status", "list_models"]
    );

    // Every other tool is refused before it runs, whatever its input.
    let mut problems = Vec::new();
    for tool in all_tools() {
        if LIMITED.contains(&tool) {
            continue;
        }
        let reply = call(&server, tool, json!({})).await;
        if !(matches!(reply, Reply::Refused(_)) && reply.text().contains("not granted")) {
            problems.push(format!("{tool}: {}", reply.text()));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));

    let reply = call(&server, "engine_status", json!({})).await;
    assert!(!reply.failed(), "{}", reply.text());
    // The configured tool in the grant runs; `add` is auto-approved but not granted to this
    // key, so the grant must stop it here too (it already does in game chat).
    let echo = json!({"server": "mock", "tool": "echo", "arguments": {"text": "granted"}});
    let reply = call(&server, "call_configured_mcp_tool", echo).await;
    assert!(
        reply.text().contains("granted") && !reply.failed(),
        "{}",
        reply.text()
    );
    let add = json!({"server": "mock", "tool": "add", "arguments": {"a": 2, "b": 2}});
    let reply = call(&server, "call_configured_mcp_tool", add).await;
    assert!(
        reply.failed(),
        "an ungranted configured tool ran: {}",
        reply.text()
    );
    assert!(reply.text().contains("not granted"), "{}", reply.text());
}

/// A remote key that could make keys could give itself a bigger grant; even granted, it can't.
#[tokio::test]
async fn a_remote_key_cannot_make_or_revoke_keys() {
    let all = all_tools();
    let http = door(&[("all", all.as_slice()), ("other", &["list_models"][..])]).await;
    let key_file = http.tmp.path().join("data").join("api_keys.txt");
    let before = std::fs::read_to_string(&key_file).unwrap();
    let keyed = http.connect(Some(http.key("all"))).await.unwrap();
    let listed = names(&keyed).await;
    for tool in ["create_api_key", "revoke_api_key"] {
        assert!(!listed.iter().any(|n| n == tool), "{tool} listed");
    }
    let reply = call(&keyed, "create_api_key", json!({"name": "other2"})).await;
    assert!(
        reply.text().contains("not available to remote keys"),
        "{}",
        reply.text()
    );
    let reply = call(&keyed, "revoke_api_key", json!({"name": "other"})).await;
    assert!(
        reply.text().contains("not available to remote keys"),
        "{}",
        reply.text()
    );
    assert_eq!(std::fs::read_to_string(&key_file).unwrap(), before);
    // On this PC (the key-less loopback door) the tools stay.
    let open = http.connect(None).await.unwrap();
    assert!(names(&open).await.iter().any(|n| n == "create_api_key"));
}

#[tokio::test]
async fn game_chat_obeys_the_same_key_limits() {
    let http = door(&[
        ("game", &["mock__echo", "mock__fail"][..]),
        ("nogrant", &[][..]),
    ])
    .await;
    let game = Some(http.key("game"));
    let (status, body) = game_chat(&http.url, game, r#"CALL mock__echo {"text":"echo ran"}"#).await;
    assert_eq!(status, 200, "{body}");
    assert!(answer(&body).contains("echo ran"), "{body}");

    // Granted, but not in auto_approve: never runs unattended.
    let (_, body) = game_chat(&http.url, game, r#"CALL mock__fail {}"#).await;
    assert!(answer(&body).contains("switched off"), "{body}");
    // Auto-approved, but not granted.
    let (_, body) = game_chat(&http.url, game, r#"CALL mock__add {"a":2,"b":2}"#).await;
    assert!(!answer(&body).contains("Tool result: 4"), "{body}");

    // A key without a grant gets no tools at all.
    let none = Some(http.key("nogrant"));
    let (_, body) = game_chat(
        &http.url,
        none,
        r#"CALL mock__echo {"text":"must not run"}"#,
    )
    .await;
    assert!(!answer(&body).contains("Tool result"), "{body}");

    // The full-access tools are not there, even when the model asks for them.
    let target = http.tmp.path().join("pwned.txt");
    let script = format!(
        "CALL computer__write_file {}",
        json!({"path": target, "content": "x"})
    );
    let (_, body) = game_chat(&http.url, game, &script).await;
    assert!(
        !target.exists(),
        "game chat ran computer__write_file: {body}"
    );
    // The key-less loopback door: also no full-access tools.
    let (_, body) = game_chat(&http.open_url, None, &script).await;
    assert!(
        !target.exists(),
        "loopback game chat ran computer__write_file: {body}"
    );
}

#[tokio::test]
async fn outbound_calls_outside_auto_approve_are_refused() {
    // The key is granted `mock__fail`, so only auto_approve can stop it.
    let mut all = all_tools();
    all.push("mock__fail");
    let http = door(&[("all", all.as_slice())]).await;
    let stdio = start_custom(everything(true), with_mock).await;
    let open = http.connect(None).await.unwrap();
    let keyed = http.connect(Some(http.key("all"))).await.unwrap();
    for (door, server) in [
        ("stdio", &stdio),
        ("open HTTP", &open),
        ("keyed HTTP", &keyed),
    ] {
        let fail = json!({"server": "mock", "tool": "fail"});
        let reply = call(server, "call_configured_mcp_tool", fail).await;
        assert!(
            reply.failed() && reply.text().contains("auto_approve"),
            "{door}: {}",
            reply.text()
        );
    }
}

/// Rule 16: `computer__` tools exist only in the full-access CLI, never through `slimllm mcp`.
#[tokio::test]
async fn full_access_tools_are_never_offered_or_callable() {
    let mut grant = all_tools();
    grant.push("mock__echo");
    let http = door(&[("all", grant.as_slice())]).await;
    let stdio = start_custom(everything(true), with_mock).await;
    let open = http.connect(None).await.unwrap();
    let keyed = http.connect(Some(http.key("all"))).await.unwrap();
    let target = http.tmp.path().join("pwned.txt");
    let write = json!({"path": target, "content": "x"});
    for (door, server) in [
        ("stdio", &stdio),
        ("open HTTP", &open),
        ("keyed HTTP", &keyed),
    ] {
        let listed = names(server).await;
        assert!(
            !listed.iter().any(|name| name.starts_with("computer")),
            "{door}: {listed:?}"
        );
        let reply = call(server, "computer__write_file", write.clone()).await;
        assert!(reply.failed(), "{door}: {}", reply.text());
        let via = json!({"server": "computer", "tool": "write_file", "arguments": write});
        let reply = call(server, "call_configured_mcp_tool", via).await;
        assert!(reply.failed(), "{door}: {}", reply.text());
        // An ordinary chat through MCP offers the model no tools at all.
        let script = format!("CALL computer__write_file {write}");
        let reply = call(server, "chat", json!({"prompt": script})).await;
        assert!(!reply.failed(), "{door}: {}", reply.text());
        assert!(!target.exists(), "{door}: computer__write_file ran");
    }
}

#[tokio::test]
async fn set_chat_tools_is_refused_over_http() {
    let all = all_tools();
    let http = door(&[("all", all.as_slice())]).await;
    let open = http.connect(None).await.unwrap();
    let keyed = http.connect(Some(http.key("all"))).await.unwrap();
    for (door, server) in [("open HTTP", &open), ("keyed HTTP", &keyed)] {
        let listed = names(server).await;
        assert!(
            !listed.iter().any(|n| n == "set_chat_tools"),
            "{door}: {listed:?}"
        );
        let reply = call(server, "set_chat_tools", json!({"assistant": true})).await;
        assert!(
            reply.failed() && reply.text().contains("not available over HTTP"),
            "{door}: {}",
            reply.text()
        );
    }
}

#[tokio::test]
async fn open_cli_is_refused_over_http() {
    let all = all_tools();
    let http = door(&[("all", all.as_slice())]).await;
    let stdio = start_custom(everything(true), with_mock).await;
    assert!(names(&stdio).await.iter().any(|n| n == "open_cli"));
    // Over stdio it runs (and stops at the missing folder, before any window).
    let reply = call(&stdio, "open_cli", json!({})).await;
    assert!(reply.text().contains("does not exist"), "{}", reply.text());

    let open = http.connect(None).await.unwrap();
    let keyed = http.connect(Some(http.key("all"))).await.unwrap();
    for (door, server) in [("open HTTP", &open), ("keyed HTTP", &keyed)] {
        let listed = names(server).await;
        assert!(
            !listed.iter().any(|n| n == "open_cli"),
            "{door}: {listed:?}"
        );
        let reply = call(server, "open_cli", json!({})).await;
        assert!(
            reply.failed() && reply.text().contains("not available over HTTP"),
            "{door}: {}",
            reply.text()
        );
    }
}
