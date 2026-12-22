//! `slimllm mcp` end to end over stdio: an MCP client starts the real binary, which starts
//! and stops the mock engine as `engine.command`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use rmcp::ServiceExt as _;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use slimllm_core::engine::process::is_alive;

fn mock_engine() -> PathBuf {
    let slimllm = PathBuf::from(env!("CARGO_BIN_EXE_slimllm"));
    let mock = slimllm.with_file_name(format!("mock-engine{}", std::env::consts::EXE_SUFFIX));
    if !mock.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "mock-engine"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    mock
}

fn write_config(dir: &Path) -> PathBuf {
    let models = dir.join("models");
    std::fs::create_dir_all(&models).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = format!(
        "config_version = 1\n[paths]\ndata_dir = '{}'\n[engine]\ncommand = '{}'\nport = {port}\n\
         models_dir = '{}'\nstartup_timeout_secs = 20\n[mcp_server]\nallow_engine_control = true\n",
        dir.join("data").display(),
        mock_engine().display(),
        models.display(),
    );
    let path = dir.join("slimllm.toml");
    std::fs::write(&path, config).unwrap();
    path
}

async fn call(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
    name: &str,
) -> serde_json::Value {
    let result = client
        .call_tool(CallToolRequestParams::new(name.to_owned()))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(false), "{name}: {result:?}");
    result.structured_content.unwrap_or_default()
}

#[tokio::test]
async fn mcp_host_starts_queries_and_stops_the_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let config = write_config(tmp.path());
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_slimllm"));
    command
        .arg("--config")
        .arg(&config)
        .arg("mcp")
        .env("RUST_LOG", "info");
    let client = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    // `[voice]` is off in this config, so its tools are not offered.
    let voice = if cfg!(feature = "voice") {
        slimllm_mcp::server::VOICE_TOOLS.len()
    } else {
        0
    };
    assert_eq!(tools.len(), slimllm_mcp::server::ALL_TOOLS.len() - voice);
    assert_eq!(call(&client, "engine_status").await["running"], false);

    let started = call(&client, "start_engine").await;
    assert_eq!(started["already_running"], false);
    let status = call(&client, "engine_status").await;
    assert_eq!(status["running"], true, "{status}");
    let engine_pid = status["engine_pid"].as_u64().unwrap() as u32;
    let models = call(&client, "list_models").await;
    assert_eq!(models["engine_running"], true);
    assert_eq!(models["models"][0]["id"], "mock-model");

    let stopped = call(&client, "stop_engine").await;
    assert_eq!(stopped["was_running"], true);
    let mut gone = false;
    for _ in 0..50 {
        if !is_alive(engine_pid) {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(gone, "engine {engine_pid} still running");
    client.cancel().await.unwrap();

    // Logs went to the log file, never to stdout (which carried the protocol).
    let log = std::fs::read_to_string(tmp.path().join("data").join("logs").join("slimllm-mcp.log"))
        .unwrap();
    assert!(log.contains("MCP server starting on stdio"), "{log}");
}
