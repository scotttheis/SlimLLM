//! `slimllm start/status/models/stop` end to end, with the mock engine as `engine.command`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use slimllm_core::engine::process::is_alive;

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

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn write_config(dir: &Path, host: &str) -> PathBuf {
    let models = dir.join("my models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("tiny.Q4.gguf"), [0u8; 10]).unwrap();
    let config = format!(
        "config_version = 1\n[paths]\ndata_dir = '{}'\n[engine]\ncommand = '{}'\nhost = '{host}'\n\
         port = {}\nmodels_dir = '{}'\nstartup_timeout_secs = 20\n",
        dir.join("data dir").display(),
        mock_engine().display(),
        free_port(),
        models.display(),
    );
    let path = dir.join("slimllm.toml");
    std::fs::write(&path, config).unwrap();
    path
}

fn slimllm(config: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(config)
        .args(args)
        .env_remove("RUST_LOG")
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn wait_gone(pid: u32) -> bool {
    let started = Instant::now();
    while is_alive(pid) {
        if started.elapsed() > Duration::from_secs(10) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

#[test]
fn start_status_models_stop_leave_no_process() {
    let tmp = tempfile::tempdir().unwrap();
    let config = write_config(tmp.path(), "127.0.0.1");

    let offline = slimllm(&config, &["models", "--json"]);
    assert!(offline.status.success(), "{offline:?}");
    let list: serde_json::Value = serde_json::from_slice(&offline.stdout).unwrap();
    assert_eq!(list[0]["id"], "tiny.Q4");
    assert_eq!(list[0]["size_bytes"], 10);
    assert!(list[0]["status"].is_null());

    let started = slimllm(&config, &["start"]);
    assert!(started.status.success(), "{started:?}");
    assert!(stdout(&started).contains("started in the background"));

    let state_path = tmp.path().join("data dir").join("run-state.json");
    let state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
    let serve_pid = state["serve_pid"].as_u64().unwrap() as u32;
    // The engine PID is recorded once the supervisor reports Running.
    let deadline = Instant::now() + Duration::from_secs(5);
    let engine_pid = loop {
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
        if let Some(pid) = state["engine_pid"].as_u64() {
            break pid as u32;
        }
        assert!(Instant::now() < deadline, "engine_pid never written");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(is_alive(serve_pid) && is_alive(engine_pid));

    let again = slimllm(&config, &["start"]);
    assert!(stdout(&again).contains("already running"), "{again:?}");

    let status = stdout(&slimllm(&config, &["status"]));
    assert!(status.contains("SlimLLM is running."), "{status}");
    assert!(status.contains("mock-model (loaded)"), "{status}");
    assert!(
        status.contains(&format!("Engine PID:  {engine_pid}")),
        "{status}"
    );

    let models = stdout(&slimllm(&config, &["models"]));
    assert!(
        models.contains("mock-model") && models.contains("loaded"),
        "{models}"
    );

    let stopped = slimllm(&config, &["stop"]);
    assert!(stopped.status.success(), "{stopped:?}");
    assert!(stdout(&stopped).contains("SlimLLM stopped."));
    assert!(
        wait_gone(serve_pid),
        "serve process {serve_pid} still alive"
    );
    assert!(
        wait_gone(engine_pid),
        "engine process {engine_pid} still alive"
    );
    assert!(!state_path.exists());

    let status = stdout(&slimllm(&config, &["status"]));
    assert!(status.contains("not running"), "{status}");
    let stop_again = slimllm(&config, &["stop"]);
    assert!(stdout(&stop_again).contains("not running"));
}

#[test]
fn remote_host_without_opt_in_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let config = write_config(tmp.path(), "0.0.0.0");
    let output = slimllm(&config, &["start"]);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("allow_remote"), "{error}");
}

/// A PID file left behind after a crash, whose PIDs the OS has since given to other
/// programs: `stop` must clean up the file and leave those programs alone.
#[test]
fn stale_state_with_reused_pids_never_stops_other_programs() {
    let tmp = tempfile::tempdir().unwrap();
    let config = write_config(tmp.path(), "127.0.0.1");
    // Stands in for an unrelated program that now owns the recorded PIDs.
    let mut other = Command::new(mock_engine())
        .args(["--port", &free_port().to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = other.id();
    let data = tmp.path().join("data dir");
    std::fs::create_dir_all(&data).unwrap();
    let state = serde_json::json!({
        "format_version": 1, "serve_pid": pid, "engine_pid": pid,
        "base_url": "http://127.0.0.1:1", "port": 1, "log_path": "x.log",
        "serve_name": "slimllm", "engine_name": "llama-server"
    });
    std::fs::write(data.join("run-state.json"), state.to_string()).unwrap();

    let status = stdout(&slimllm(&config, &["status"]));
    let stopped = slimllm(&config, &["stop"]);
    let survived = is_alive(pid);
    let _ = other.kill();
    let _ = other.wait();
    assert!(status.contains("not running"), "{status}");
    assert!(stopped.status.success(), "{stopped:?}");
    assert!(survived, "stop killed an unrelated process");
    assert!(!data.join("run-state.json").exists());
}

/// `stop` (or closing the app) while the engine is still loading: the server answers the
/// request itself instead of being force-stopped after 15 s.
#[test]
fn stop_works_while_the_engine_is_still_starting() {
    let tmp = tempfile::tempdir().unwrap();
    let config = write_config(tmp.path(), "127.0.0.1");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("extra_args = ['--startup-delay-ms', '60000']\n");
    std::fs::write(&config, text).unwrap();
    let mut serve = Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(&config)
        .arg("serve")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let state = tmp.path().join("data dir").join("run-state.json");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !state.exists() {
        assert!(Instant::now() < deadline, "serve never wrote its state");
        std::thread::sleep(Duration::from_millis(50));
    }

    let stopped = slimllm(&config, &["stop"]);
    let said = String::from_utf8_lossy(&stopped.stderr).into_owned();
    let _ = serve.kill();
    let _ = serve.wait();
    assert!(stopped.status.success(), "{stopped:?}");
    assert!(!said.contains("force-stopped"), "{said}");
    assert!(!state.exists());
}
