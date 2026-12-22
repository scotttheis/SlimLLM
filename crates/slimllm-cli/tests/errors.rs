//! The error log end to end: a failing command is recorded, `slimllm errors` shows it, and the
//! `recent_errors` MCP tool returns it.

use std::path::{Path, PathBuf};
use std::process::Command;

use rmcp::ServiceExt as _;
use rmcp::model::{CallToolRequestParams, JsonObject};
use rmcp::transport::TokioChildProcess;

fn write_config(dir: &Path) -> PathBuf {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = format!(
        "config_version = 1\n[paths]\ndata_dir = '{}'\n[engine]\n\
         command = 'no-such-engine-program-xyz'\nport = {port}\nmodels_dir = '{}'\n",
        dir.join("data").display(),
        dir.join("models").display(),
    );
    std::fs::create_dir_all(dir.join("models")).unwrap();
    let path = dir.join("slimllm.toml");
    std::fs::write(&path, config).unwrap();
    path
}

fn slimllm(config: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(config)
        .args(args)
        .output()
        .unwrap()
}

#[tokio::test]
async fn failed_command_is_logged_and_readable_by_cli_and_mcp() {
    let tmp = tempfile::tempdir().unwrap();
    let config = write_config(tmp.path());

    let empty = slimllm(&config, &["errors"]);
    assert!(empty.status.success());
    assert!(String::from_utf8_lossy(&empty.stdout).contains("No errors recorded"));

    let failed = slimllm(&config, &["start"]);
    assert!(
        !failed.status.success(),
        "start must fail without an engine program"
    );

    let shown = slimllm(&config, &["errors"]);
    let text = String::from_utf8_lossy(&shown.stdout);
    assert!(text.contains("[command-failed]"), "{text}");
    assert!(text.contains("start"), "{text}");
    assert!(text.contains("no-such-engine-program-xyz"), "{text}");
    let file = tmp.path().join("data").join("logs").join("errors.log");
    assert!(file.exists());

    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_slimllm"));
    command.arg("--config").arg(&config).arg("mcp");
    let client = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let mut args = JsonObject::new();
    args.insert("max_lines".into(), 50.into());
    let result = client
        .call_tool(CallToolRequestParams::new("recent_errors").with_arguments(args))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(false), "{result:?}");
    let value = result.structured_content.unwrap();
    let text = value["text"].as_str().unwrap();
    assert!(text.contains("[command-failed]"), "{text}");
    assert!(value["path"].as_str().unwrap().ends_with("errors.log"));
    client.cancel().await.unwrap();
}

#[test]
fn the_error_log_can_be_read_when_the_config_is_broken() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("slimllm.toml");
    std::fs::write(&config, "this is not toml [").unwrap();
    // Only reads: the default error log is the user's own.
    let shown = slimllm(&config, &["errors", "--lines", "1"]);
    let out = String::from_utf8_lossy(&shown.stdout);
    let said = String::from_utf8_lossy(&shown.stderr);
    assert!(shown.status.success(), "{out}{said}");
    assert!(out.contains("errors.log"), "{out}");
    assert!(said.contains("config"), "{said}");
}
