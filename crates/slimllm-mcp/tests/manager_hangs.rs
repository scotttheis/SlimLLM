//! Servers that never answer (15.3): they must not hang the manager's start, and one broken
//! server must not slow down the configured-MCP tools that name another.

use std::time::{Duration, Instant};

use rmcp::model::CallToolRequestParams;
use rmcp::{ServiceExt as _, model::CallToolResult};
use serde_json::json;
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use slimllm_core::paths::AppPaths;
use slimllm_mcp::client::{McpManager, ServerStatus};
use slimllm_mcp::{ServerContext, SlimServer};

fn stdio(name: &str, args: &[&str], timeout_secs: u64) -> McpServerEntry {
    McpServerEntry {
        name: name.into(),
        transport: McpTransport::Stdio,
        command: Some(mock_engine::binaries::mock_mcp().display().to_string()),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        env: Default::default(),
        cwd: None,
        url: None,
        headers: Default::default(),
        enabled: true,
        tools_allow: None,
        tools_deny: Vec::new(),
        auto_approve: vec!["echo".into()],
        timeout_secs,
        sampling: false,
        elicitation: false,
        roots: Vec::new(),
        log_level: None,
        protocol: Default::default(),
    }
}

#[tokio::test]
async fn a_server_that_never_answers_its_lists_does_not_hang_the_start() {
    let tmp = tempfile::tempdir().unwrap();
    let entry = stdio("quiet", &["--silent-lists"], 3);
    // Before the fix `start` waited forever for `resources/list`.
    let (manager, _events) = tokio::time::timeout(
        Duration::from_secs(30),
        McpManager::start(&[entry], tmp.path().to_path_buf(), Default::default()),
    )
    .await
    .expect("start returns although the lists never answer");
    let servers = manager.servers().await;
    assert_eq!(servers[0].status, ServerStatus::Ready);
    assert!(servers[0].resources.is_empty() && servers[0].prompts.is_empty());
    let tools = manager.tools().await;
    assert!(
        tools.iter().any(|(name, _)| name == "quiet__echo"),
        "{tools:?}"
    );
    manager.shutdown().await;
}

async fn call(server: SlimServer, name: &str, args: serde_json::Value) -> CallToolResult {
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let running = server.serve(server_io).await.unwrap();
        let _ = running.waiting().await;
    });
    let client = ().serve(client_io).await.unwrap();
    let params = CallToolRequestParams::new(name.to_owned())
        .with_arguments(args.as_object().unwrap().clone());
    client.call_tool(params).await.unwrap()
}

#[tokio::test]
async fn configured_tools_do_not_wait_for_a_hung_server_they_do_not_name() {
    let tmp = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    // Listed first: before the fix every call started every server and waited 8 s here.
    config.mcp.push(stdio("hung", &["--silent"], 8));
    config.mcp.push(stdio("ok", &[], 20));
    let server = SlimServer::new(ServerContext {
        config,
        config_path: None,
        paths: AppPaths::from_roots(tmp.path().join("c"), tmp.path().join("d"), None),
        client: ClientSettings {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            model: None,
        },
        exe: "slimllm-not-used-here".into(),
    })
    .unwrap();

    let started = Instant::now();
    let result = call(
        server.clone(),
        "call_configured_mcp_tool",
        json!({"server": "ok", "tool": "echo", "arguments": {"text": "fast"}}),
    )
    .await;
    let took = started.elapsed();
    assert_eq!(result.is_error, Some(false), "{result:?}");
    assert!(took < Duration::from_secs(6), "took {took:?}");

    let started = Instant::now();
    let result = call(
        server,
        "read_configured_resource",
        json!({"server": "ok", "uri": "mock://hello"}),
    )
    .await;
    let took = started.elapsed();
    assert_eq!(result.is_error, Some(false), "{result:?}");
    assert!(took < Duration::from_secs(6), "took {took:?}");
}
