//! The GPU lease end to end with the mock engine as `engine.command` (task 9.4): take stops
//! the real background server and refuses `start`/`serve`; give back starts it again.
#![cfg(feature = "audio")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use slimllm_audio::lease::{self, EngineHost, GpuProbe, SlimHost, TokioClock};
use slimllm_core::config::Config;
use slimllm_core::engine::process::is_alive;
use slimllm_core::paths::AppPaths;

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
    std::fs::write(models.join("tiny.Q4.gguf"), [0u8; 10]).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = format!(
        "config_version = 1\n[paths]\ndata_dir = '{}'\n[engine]\ncommand = '{}'\nport = {port}\n\
         models_dir = '{}'\nstartup_timeout_secs = 20\n",
        dir.join("data").display(),
        mock_engine().display(),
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

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

struct FixedProbe;
impl GpuProbe for FixedProbe {
    fn used_mb(&self) -> Option<u32> {
        Some(1_000)
    }
}

fn engine_pid(data: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(data.join("run-state.json")).ok()?;
    serde_json::from_str::<serde_json::Value>(&text).ok()?["engine_pid"]
        .as_u64()
        .map(|p| p as u32)
}

#[tokio::test]
async fn take_stops_the_engine_refuses_start_and_give_back_restarts_it() {
    let tmp = tempfile::tempdir().unwrap();
    let config_path = write_config(tmp.path());
    let data = tmp.path().join("data");
    let config = Config::load(Some(&config_path)).unwrap();
    let paths = AppPaths::resolve(&config).unwrap();
    let host = SlimHost {
        config,
        config_path: Some(config_path.clone()),
        paths: paths.clone(),
        exe: env!("CARGO_BIN_EXE_slimllm").into(),
    };

    let started = slimllm(&config_path, &["start"]);
    assert!(started.status.success(), "start: {}", text(&started));
    let before = engine_pid(&data).expect("engine pid recorded");
    assert!(is_alive(before));
    assert_eq!(host.loaded_models().await.unwrap(), ["mock-model"]);
    let free = text(&slimllm(&config_path, &["audio", "status"]));
    assert!(free.contains("GPU is free"), "{free}");

    let taken = lease::take_gpu(&host, &FixedProbe, &paths, "kokoro")
        .await
        .unwrap();
    assert_eq!(taken.previous_models, ["mock-model"]);
    assert!(taken.engine_was_running);
    let deadline = Instant::now() + Duration::from_secs(10);
    while is_alive(before) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!is_alive(before), "the engine process was stopped");

    // `start` and `serve` refuse with the plan's message.
    for command in ["start", "serve"] {
        let out = slimllm(&config_path, &[command]);
        let said = text(&out);
        assert!(!out.status.success(), "{command}: {said}");
        assert!(said.contains("GPU held by Audio (pid"), "{command}: {said}");
        assert!(said.contains("slimllm audio release"), "{command}: {said}");
    }
    let status = text(&slimllm(&config_path, &["audio", "status"]));
    assert!(status.contains("held by Audio"), "{status}");
    // The owner (this test) is alive, so a plain release is for another process: this pid
    // is ours, so it is released here. A foreign living owner is covered by unit tests.
    let giving = lease::give_back(taken, &host, &FixedProbe, &TokioClock, &paths)
        .await
        .unwrap();
    assert!(giving.engine_restarted);
    let after = engine_pid(&data).expect("engine started again");
    assert!(
        is_alive(after) && after != before,
        "before {before}, after {after}"
    );
    let free = text(&slimllm(&config_path, &["audio", "status"]));
    assert!(free.contains("GPU is free"), "{free}");
    let stopped = slimllm(&config_path, &["stop"]);
    assert!(stopped.status.success(), "stop: {}", text(&stopped));
}

#[test]
fn release_command_removes_a_crashed_owners_lease_and_restarts_the_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let config_path = write_config(tmp.path());
    let data = tmp.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    // A lease whose owner no longer exists, left by a crash after the engine was stopped.
    std::fs::write(
        data.join("gpu_lease.json"),
        r#"{"format_version":1,"owner":"audio","pid":4294967290,"model":"kokoro",
            "restart_engine":true,"since":0}"#,
    )
    .unwrap();

    let out = slimllm(&config_path, &["audio", "release"]);
    let said = text(&out);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("Released the GPU lease"), "{said}");
    assert!(said.contains("started again"), "{said}");
    assert!(!data.join("gpu_lease.json").exists());
    let pid = engine_pid(&data).expect("engine running after release");
    assert!(is_alive(pid));
    let stopped = slimllm(&config_path, &["stop"]);
    assert!(stopped.status.success(), "stop: {}", text(&stopped));

    let again = text(&slimllm(&config_path, &["audio", "release"]));
    assert!(again.contains("does not hold the GPU"), "{again}");
}
