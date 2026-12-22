//! `slimllm mcp list`, `slimllm mcp call` and `slimllm chat --tools` with `mock-mcp` and the
//! mock engine.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

fn sibling(name: &str, package: &str) -> PathBuf {
    let slimllm = PathBuf::from(env!("CARGO_BIN_EXE_slimllm"));
    let path = slimllm.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", package, "--bin", name])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Mock(Child);

impl Drop for Mock {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_engine() -> (Mock, String) {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new(sibling("mock-engine", "mock-engine"))
        .args(["--port", &port.to_string()])
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "mock engine did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    (Mock(child), format!("http://127.0.0.1:{port}"))
}

fn config(dir: &Path) -> PathBuf {
    let mock = sibling("mock-mcp", "mock-engine");
    let text = format!(
        "config_version = 1\n[paths]\ndata_dir = '{}'\n\
         [[mcp]]\nname = \"ok\"\ncommand = '{}'\nauto_approve = [\"echo\"]\n\
         [[mcp]]\nname = \"broken\"\ncommand = '{}'\nargs = [\"--fail-start\"]\n",
        dir.join("data").display(),
        mock.display(),
        mock.display()
    );
    let path = dir.join("slimllm.toml");
    std::fs::write(&path, text).unwrap();
    path
}

fn slimllm(config: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(config)
        .args(args)
        .env("RUST_LOG", "off")
        .env_remove("SLIMLLM_URL")
        .env_remove("SLIMLLM_KEY")
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

#[test]
fn list_and_call() {
    let tmp = tempfile::tempdir().unwrap();
    let config = config(tmp.path());

    let output = slimllm(&config, &["mcp", "list"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let out = text(&output.stdout);
    assert!(
        out.contains("ok: ready") && out.contains("tool     echo"),
        "{out}"
    );
    assert!(
        out.contains("resource mock://hello") && out.contains("prompt   greet"),
        "{out}"
    );
    assert!(out.contains("broken: failed"), "{out}");

    let output = slimllm(&config, &["mcp", "list", "--json"]);
    let list: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(list[0]["name"], "ok");
    assert_eq!(list[0]["tools"].as_array().unwrap().len(), 4);

    let output = slimllm(&config, &["mcp", "call", "ok", "add", r#"{"a":2,"b":3}"#]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "5\n");

    let output = slimllm(&config, &["mcp", "call", "ok", "fail"]);
    assert!(!output.status.success());
    assert!(text(&output.stdout).contains("always fails"));

    let output = slimllm(&config, &["mcp", "call", "ok", "add", "[1]"]);
    assert!(
        text(&output.stderr).contains("JSON object"),
        "{}",
        text(&output.stderr)
    );
    let output = slimllm(&config, &["mcp", "call", "nope", "x"]);
    assert!(text(&output.stderr).contains("no [[mcp]] server named 'nope'"));
    let output = slimllm(&config, &["mcp", "call", "broken", "echo"]);
    assert!(
        text(&output.stderr).contains("'broken' failed"),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn chat_with_tools_runs_auto_approved_tools_only_unless_yes() {
    let tmp = tempfile::tempdir().unwrap();
    let config = config(tmp.path());
    let (_engine, url) = start_engine();

    let output = slimllm(
        &config,
        &[
            "chat",
            "--tools",
            "--url",
            &url,
            r#"CALL ok__echo {"text":"hi"}"#,
        ],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "Tool result: hi\n");
    let err = text(&output.stderr);
    assert!(
        err.contains(r#"[tool] ok__echo {"text":"hi"}"#) && err.contains("-> hi"),
        "{err}"
    );
    assert!(err.contains("MCP server 'broken' failed"), "{err}");

    // `add` is not auto-approved: refused, and the model is told.
    let script = r#"CALL ok__add {"a":2,"b":3}"#;
    let output = slimllm(&config, &["chat", "--tools", "--url", &url, script]);
    assert_eq!(
        text(&output.stdout),
        "Tool result: Error: the user denied this tool call.\n"
    );
    assert!(text(&output.stderr).contains("ok__add denied"));

    let output = slimllm(
        &config,
        &["chat", "--tools", "--yes", "--url", &url, script],
    );
    assert_eq!(text(&output.stdout), "Tool result: 5\n");
    assert!(text(&output.stderr).contains("warning: --yes"));

    // Without --tools nothing is offered to the model.
    let output = slimllm(&config, &["chat", "--url", &url, "hi"]);
    assert_eq!(text(&output.stdout), "Hello from mock engine.\n");
}
