//! `slimllm chat` end to end against the mock engine binary.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// The mock engine binary, built next to `slimllm` by `cargo nextest run --workspace`;
/// built here if this test runs on its own.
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

/// Kills the mock when the test ends, also on a failed assertion.
struct Mock(Child);

impl Drop for Mock {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_mock() -> (Mock, String) {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new(mock_engine())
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
    let path = dir.join("slimllm.toml");
    std::fs::write(
        &path,
        format!(
            "config_version = 1\n[paths]\ndata_dir = '{}'\n",
            dir.join("data").display()
        ),
    )
    .unwrap();
    path
}

fn chat(config: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(config)
        .arg("chat")
        .args(args)
        .env("RUST_LOG", "off")
        .env_remove("SLIMLLM_URL")
        .env_remove("SLIMLLM_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(stdin.unwrap_or("").as_bytes()).unwrap();
    drop(input);
    child.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

#[test]
fn answers_stream_to_stdout() {
    let tmp = tempfile::tempdir().unwrap();
    let config = config(tmp.path());
    let (_mock, url) = start_mock();

    let output = chat(&config, &["hi", "--url", &url], None);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "Hello from mock engine.\n");
    assert_eq!(text(&output.stderr), "");

    // The question from stdin, with a system prompt: two messages reach the server.
    let output = chat(
        &config,
        &["--url", &url, "--system", "assistant"],
        Some("COUNT\n"),
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "messages: 2\n");

    // The named model is used and no sampler settings are sent.
    let output = chat(
        &config,
        &["PARAMS", "--url", &url, "--model", "mock-model-2"],
        None,
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let params: serde_json::Value = serde_json::from_str(text(&output.stdout).trim()).unwrap();
    assert_eq!(params, serde_json::json!({}));
}

#[test]
fn mistakes_are_clear_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let config = config(tmp.path());
    let (_mock, url) = start_mock();

    let output = chat(&config, &["hi", "--url", &url, "--system", "nope"], None);
    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("no system prompt named 'nope'") && stderr.contains("assistant"),
        "{stderr}"
    );
    assert!(output.stdout.is_empty());

    let output = chat(&config, &["--url", &url], Some("  \n"));
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("the question is empty"));

    let output = chat(&config, &["hi", "--url", "http://127.0.0.1:9"], None);
    assert!(!output.status.success());
    assert!(
        text(&output.stderr).contains("error:"),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn bench_reports_each_request_and_a_summary() {
    let tmp = tempfile::tempdir().unwrap();
    let config = config(tmp.path());
    let (_mock, url) = start_mock();
    let output = Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(&config)
        .args(["bench", "-n", "3", "--url", &url, "--max-tokens", "8"])
        .env("RUST_LOG", "off")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let out = text(&output.stdout);
    assert!(
        out.contains("Benchmark: 3 request(s) to mock-model"),
        "{out}"
    );
    for i in 1..=3 {
        assert!(out.contains(&format!("#{i}:")), "{out}");
    }
    assert!(
        out.contains("123.5 tok/s") && out.contains("Latency: min"),
        "{out}"
    );
    assert!(
        out.contains("Generation speed: average 123.5 tok/s"),
        "{out}"
    );
}
