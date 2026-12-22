//! `slimllm mcp` resources, prompts and Streamable HTTP mode.

use std::collections::BTreeMap;
use std::sync::Arc;

use rmcp::ServiceExt as _;
use rmcp::model::{GetPromptRequestParams, ReadResourceRequestParams, ResourceContents};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::json;
use slimllm_core::chats::{Chat, ChatMessage, ChatStore, JsonChatStore};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::keys::{create_key, revoke_key};
use slimllm_core::paths::AppPaths;
use slimllm_mcp::http::{HttpOptions, access_keys, router, router_with_key_file};
use slimllm_mcp::{ServerContext, SlimServer};

fn server(tmp: &std::path::Path, config: Config) -> (SlimServer, AppPaths) {
    let models = tmp.join("models");
    std::fs::create_dir_all(&models).unwrap();
    let paths = AppPaths::from_roots(tmp.join("config"), tmp.join("data"), Some(models));
    let server = SlimServer::new(ServerContext {
        config,
        config_path: None,
        paths: paths.clone(),
        client: ClientSettings {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            model: None,
        },
        exe: "x".into(),
    })
    .unwrap();
    (server, paths)
}

fn text(contents: &[ResourceContents]) -> String {
    match &contents[0] {
        ResourceContents::TextResourceContents { text, .. } => text.clone(),
        other => panic!("expected text, got {other:?}"),
    }
}

#[tokio::test]
async fn resources_and_prompts() {
    let tmp = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    config.client.key = Some("sl-very-secret".into());
    config.mcp = slimllm_core::config::Config::from_toml(
        "config_version = 1
[[mcp]]
name = \"s\"
command = \"x\"
env = { A = \"literal-secret\", B = \"${FROM_ENV}\" }
",
    )
    .unwrap()
    .mcp;
    let (server, paths) = server(tmp.path(), config);
    let logs = paths.logs_dir();
    std::fs::create_dir_all(&logs).unwrap();
    let log: Vec<String> = (1..=300).map(|i| format!("line {i}")).collect();
    std::fs::write(logs.join("llama-server.log"), log.join("\n")).unwrap();
    let mut chat = Chat::new();
    chat.title = "Saved one".into();
    chat.messages.push(ChatMessage::new("user", "hello"));
    JsonChatStore::new(paths.chats_dir())
        .save(&mut chat)
        .unwrap();

    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let running = server.serve(server_io).await.unwrap();
        let _ = running.waiting().await;
    });
    let client = ().serve(client_io).await.unwrap();

    let resources = client.list_all_resources().await.unwrap();
    let uris: Vec<&str> = resources.iter().map(|r| r.uri.as_str()).collect();
    let chat_uri = format!("slimllm://chats/{}", chat.id);
    assert_eq!(
        uris,
        [
            "slimllm://config",
            "slimllm://logs/engine",
            "slimllm://models",
            chat_uri.as_str()
        ]
    );
    let templates = client.list_all_resource_templates().await.unwrap();
    assert_eq!(templates[0].uri_template, "slimllm://chats/{id}");

    let read = |uri: &str| {
        let client = &client;
        let uri = uri.to_owned();
        async move {
            client
                .read_resource(ReadResourceRequestParams::new(uri))
                .await
                .map(|r| text(&r.contents))
        }
    };
    let config = read("slimllm://config").await.unwrap();
    assert!(!config.contains("sl-very-secret"), "{config}");
    assert!(
        !config.contains("literal-secret") && config.contains("${FROM_ENV}"),
        "{config}"
    );
    assert!(
        config.contains("(set; hidden)") && config.contains("api_keys.txt"),
        "{config}"
    );
    let log = read("slimllm://logs/engine").await.unwrap();
    assert_eq!(log.lines().count(), 200);
    assert!(log.starts_with("line 101") && log.ends_with("line 300"));
    let models = read("slimllm://models").await.unwrap();
    assert!(models.contains("\"engine_running\": false"), "{models}");
    let saved = read(&chat_uri).await.unwrap();
    assert!(saved.contains("Saved one") && saved.contains("hello"));
    assert!(read("slimllm://chats/nope").await.is_err());
    assert!(read("slimllm://other").await.is_err());

    // No system prompts file yet: no prompts.
    assert!(client.list_all_prompts().await.unwrap().is_empty());
    std::fs::write(
        paths.chat_presets_file(),
        r#"{"format_version":1,"presets":[{"name":"cool","temperature":0.1}],
            "system_prompts":[{"name":"pirate","description":"Arr","prompt":"Talk like a pirate."}]}"#,
    )
    .unwrap();
    let prompts = client.list_all_prompts().await.unwrap();
    let names: Vec<&str> = prompts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["system_pirate"]);
    let prompt = client
        .get_prompt(GetPromptRequestParams::new("system_pirate"))
        .await
        .unwrap();
    let message = serde_json::to_value(&prompt.messages[0]).unwrap();
    assert_eq!(message["content"]["text"], "Talk like a pirate.");
    assert!(
        client
            .get_prompt(GetPromptRequestParams::new("nope"))
            .await
            .is_err()
    );
}

async fn http_client(
    url: String,
    key: Option<&str>,
) -> Result<rmcp::service::RunningService<rmcp::RoleClient, ()>, String> {
    let mut config = StreamableHttpClientTransportConfig::with_uri(url);
    if let Some(key) = key {
        config = config.auth_header(key);
    }
    let transport = StreamableHttpClientTransport::from_config(config);
    ().serve(transport).await.map_err(|e| e.to_string())
}

async fn serve_router(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

#[tokio::test]
async fn http_mode_on_loopback_and_with_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let (server, _) = server(tmp.path(), Config::default());

    // Loopback: no key needed.
    let url = serve_router(router(server.clone(), None)).await;
    let client = http_client(url, None).await.unwrap();
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(
        tools.len(),
        // Over HTTP also without the window tools only the person here may use: open_link,
        // window_voice, answer_popup and set_install_folder.
        offered_without_voice() - slimllm_mcp::server::ENGINE_CONTROL_TOOLS.len() - 4
    );
    client.cancel().await.unwrap();

    // Remote mode: the bearer key is required.
    let keys = Some(Arc::new(vec!["sl-good".to_owned()]));
    let url = serve_router(router(server, keys)).await;
    assert!(http_client(url.clone(), None).await.is_err());
    assert!(http_client(url.clone(), Some("sl-bad")).await.is_err());
    let client = http_client(url, Some("sl-good")).await.unwrap();
    assert!(
        client.list_all_tools().await.unwrap().is_empty(),
        "an unnamed remote key has no default grants"
    );
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn named_remote_grants_filter_tools_reject_calls_and_bind_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let key_file = tmp.path().join("api_keys.txt");
    let game_key = create_key(&key_file, "game-pc", "2026-11-18").unwrap();
    let status_key = create_key(&key_file, "status-client", "2026-11-18").unwrap();
    let grants: BTreeMap<String, Vec<String>> = [
        ("game-pc".to_owned(), vec!["chat".to_owned()]),
        ("status-client".to_owned(), vec!["engine_status".to_owned()]),
    ]
    .into();
    let mut config = Config::default();
    config.mcp_server.grants = grants.clone();
    let (server, _) = server(tmp.path(), config);
    let url = serve_router(router_with_key_file(server, key_file.clone(), grants)).await;

    let game = http_client(url.clone(), Some(&game_key)).await.unwrap();
    let tools: Vec<String> = game
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|tool| tool.name.into_owned())
        .collect();
    assert_eq!(tools, ["chat"]);
    let denied = game
        .call_tool(rmcp::model::CallToolRequestParams::new("engine_status"))
        .await;
    assert!(
        denied.is_err(),
        "a tool outside the key grant must be refused"
    );
    game.cancel().await.unwrap();

    let status = http_client(url.clone(), Some(&status_key)).await.unwrap();
    let tools: Vec<String> = status
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|tool| tool.name.into_owned())
        .collect();
    assert_eq!(tools, ["engine_status"]);
    status.cancel().await.unwrap();

    // A raw MCP handshake captures the server-issued session ID. A different valid key
    // cannot take over that session, even if it has its own tool grant.
    let client = reqwest::Client::new();
    let browser_origin = client
        .post(&url)
        .bearer_auth(&status_key)
        .header("accept", "application/json, text/event-stream")
        .header("origin", "https://untrusted.example")
        .json(&json!({
            "jsonrpc": "2.0", "id": 9, "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "origin-test", "version": "1.0"}
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(browser_origin.status(), reqwest::StatusCode::FORBIDDEN);

    let initialize = client
        .post(&url)
        .bearer_auth(&game_key)
        .header("accept", "application/json, text/event-stream")
        .header("host", "remote-test.example")
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "session-test", "version": "1.0"}
            }
        }))
        .send()
        .await
        .unwrap();
    assert!(initialize.status().is_success());
    let session = initialize
        .headers()
        .get("mcp-session-id")
        .expect("initialize returns a session id")
        .to_str()
        .unwrap()
        .to_owned();
    let takeover = client
        .post(&url)
        .bearer_auth(&status_key)
        .header("accept", "application/json, text/event-stream")
        .header("mcp-session-id", session)
        .header("mcp-protocol-version", "2025-11-25")
        .json(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(takeover.status(), reqwest::StatusCode::FORBIDDEN);

    revoke_key(&key_file, "game-pc").unwrap();
    let revoked = client
        .post(&url)
        .bearer_auth(&game_key)
        .header("accept", "application/json, text/event-stream")
        .json(
            &json!({"jsonrpc":"2.0","id":3,"method":"initialize","params":{
                "protocolVersion":"2025-11-25","capabilities":{},
                "clientInfo":{"name":"revoked-test","version":"1.0"}
            }}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(revoked.status(), reqwest::StatusCode::UNAUTHORIZED);
}

#[test]
fn remote_addresses_follow_rule_13() {
    let options = |host: &str, allow_remote: bool, keys: &[&str]| HttpOptions {
        host: host.into(),
        port: 1,
        allow_remote,
        keys: keys.iter().map(|k| (*k).to_owned()).collect(),
        key_file: "api_keys.txt".into(),
        grants: Default::default(),
    };
    assert!(
        access_keys(&options("127.0.0.1", false, &[]))
            .unwrap()
            .is_none()
    );
    assert!(
        access_keys(&options("localhost", false, &[]))
            .unwrap()
            .is_none()
    );
    let error = access_keys(&options("0.0.0.0", false, &["k"])).unwrap_err();
    assert!(error.to_string().contains("allow_remote"), "{error}");
    let error = access_keys(&options("192.168.1.5", true, &[])).unwrap_err();
    assert!(
        error.to_string().contains("slimllm token create"),
        "{error}"
    );
    let keys = access_keys(&options("192.168.1.5", true, &["k"]))
        .unwrap()
        .unwrap();
    assert_eq!(keys.as_slice(), ["k"]);
}

/// Every tool a server built without `with_voice` offers (Voice tools need it, task 10.5).
fn offered_without_voice() -> usize {
    let voice = if cfg!(feature = "voice") {
        slimllm_mcp::server::VOICE_TOOLS.len()
    } else {
        0
    };
    slimllm_mcp::server::ALL_TOOLS.len() - voice
}
