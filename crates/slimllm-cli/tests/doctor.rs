//! `slimllm doctor` with a healthy setup (mock engine and mock MCP server) and a broken one.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

fn doctor(dir: &Path, engine: &Path, port: u16, mcp_args: &str, models: bool) -> Output {
    let models_dir = dir.join("models");
    std::fs::create_dir_all(&models_dir).unwrap();
    if models {
        std::fs::write(models_dir.join("tiny.Q4.gguf"), [0u8; 8]).unwrap();
    }
    let text = format!(
        "config_version = 1\n[paths]\ndata_dir = '{}'\n[engine]\ncommand = '{}'\nport = {port}\n\
         models_dir = '{}'\n[[mcp]]\nname = \"m\"\ncommand = '{}'\nargs = [{mcp_args}]\n\
         [audio]\nenabled = false\n",
        dir.join("data").display(),
        engine.display(),
        models_dir.display(),
        sibling("mock-mcp", "mock-engine").display(),
    );
    let config = dir.join("slimllm.toml");
    std::fs::write(&config, text).unwrap();
    Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(&config)
        .arg("doctor")
        .env("RUST_LOG", "off")
        .output()
        .unwrap()
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[cfg(feature = "audio")]
fn doctor_with_audio(dir: &Path, audio_models: &Path, ffmpeg: &str) -> Output {
    let chat_models = dir.join("chat-models");
    std::fs::create_dir_all(&chat_models).unwrap();
    std::fs::write(chat_models.join("tiny.Q4.gguf"), [0u8; 8]).unwrap();
    let engine = sibling("mock-engine", "mock-engine");
    let config_text = format!(
        "config_version = 1\n[paths]\ndata_dir = '{}'\n[engine]\ncommand = '{}'\nport = {}\n\
         models_dir = '{}'\n[audio]\nenabled = true\nmodels_dir = '{}'\nffmpeg = '{}'\n",
        dir.join("data").display(),
        engine.display(),
        free_port(),
        chat_models.display(),
        audio_models.display(),
        ffmpeg,
    );
    let config = dir.join("audio-slimllm.toml");
    std::fs::write(&config, config_text).unwrap();
    Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(&config)
        .arg("doctor")
        .env("RUST_LOG", "off")
        .output()
        .unwrap()
}

#[cfg(feature = "audio")]
#[test]
fn audio_off_prints_one_ok_line() {
    let tmp = tempfile::tempdir().unwrap();
    let output = doctor(
        tmp.path(),
        &sibling("mock-engine", "mock-engine"),
        free_port(),
        "",
        true,
    );
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{out}");
    let audio_lines: Vec<_> = out
        .lines()
        .filter(|line| line.contains(" audio:"))
        .collect();
    assert_eq!(audio_lines, ["[OK  ] audio: off ([audio] enabled = false)"]);
}

#[cfg(feature = "audio")]
#[test]
fn missing_audio_models_folder_fails_with_the_config_fix() {
    let tmp = tempfile::tempdir().unwrap();
    let renamed_models = tmp.path().join("audio-models-renamed");
    let output = doctor_with_audio(tmp.path(), &renamed_models, "");

    assert!(!output.status.success());
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(out.contains("[FAIL] audio models folder:"), "{out}");
    assert!(
        out.contains(
            "fix: set [audio] models_dir to the folder that holds Kokoro-82M (see docs/AUDIO.md)"
        ),
        "{out}"
    );
}

#[cfg(feature = "audio")]
#[test]
#[ignore = "reads the real configured speech model files using a temporary data folder"]
fn real_audio_models_have_no_doctor_failures() {
    use slimllm_core::config::{Config, config_file_path};
    use slimllm_core::engine::lease::lease_file;
    use slimllm_core::paths::AppPaths;

    let real_config = std::env::var_os("SLIMLLM_CONFIG")
        .map(PathBuf::from)
        .or_else(|| config_file_path(None))
        .expect("the real config path should be available");
    let config = Config::from_file(&real_config).expect("the real config should be readable");
    let real_paths = AppPaths::resolve(&config).expect("the real paths should resolve");
    let audio_models = config.audio.resolve_models_dir(real_paths.install_dir());

    // Doctor normally probes the data folder by writing a temporary file. Keep that probe and
    // any stale-lease cleanup inside the test tempdir while reading the configured models.
    let temp = tempfile::tempdir().unwrap();
    let data_dir = temp.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    if let Ok(lease) = std::fs::read(lease_file(&real_paths)) {
        std::fs::write(data_dir.join("gpu_lease.json"), lease).unwrap();
    }
    let chat_models = temp.path().join("chat-models");
    std::fs::create_dir_all(&chat_models).unwrap();
    std::fs::write(chat_models.join("tiny.Q4.gguf"), [0u8; 8]).unwrap();
    let engine = sibling("mock-engine", "mock-engine");
    let config_copy = temp.path().join("slimllm.toml");
    let config_text = format!(
        "config_version = 1\n[paths]\ndata_dir = '{}'\n[engine]\ncommand = '{}'\nport = {}\n\
         models_dir = '{}'\n[audio]\nenabled = {}\nmodels_dir = '{}'\nffmpeg = '{}'\n",
        data_dir.display(),
        engine.display(),
        free_port(),
        chat_models.display(),
        config.audio.enabled,
        audio_models.display(),
        config.audio.ffmpeg,
    );
    std::fs::write(&config_copy, config_text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(&config_copy)
        .arg("doctor")
        .env("RUST_LOG", "off")
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let audio_lines: Vec<_> = stdout
        .lines()
        .filter(|line| {
            line.contains("audio") || line.contains("ffmpeg") || line.contains("GPU lease")
        })
        .collect();
    println!("{}", audio_lines.join("\n"));
    assert!(output.status.success(), "{stdout}");
    assert!(
        audio_lines.iter().all(|line| !line.starts_with("[FAIL]")),
        "{}",
        audio_lines.join("\n")
    );
}

#[test]
fn healthy_setup_passes() {
    let tmp = tempfile::tempdir().unwrap();
    let engine = sibling("mock-engine", "mock-engine");
    let output = doctor(tmp.path(), &engine, free_port(), "", true);
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{out}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for line in [
        "[OK  ] config",
        "[OK  ] models: 1 model(s)",
        concat!("mock-engine ", env!("CARGO_PKG_VERSION")),
        "is writable",
        "is free",
        "this computer only",
        "[OK  ] mcp 'm': starts and lists 4 tool(s)",
        "All checks passed",
    ] {
        assert!(out.contains(line), "missing '{line}' in:\n{out}");
    }
}

#[test]
fn problems_are_named_with_fixes() {
    let tmp = tempfile::tempdir().unwrap();
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = busy.local_addr().unwrap().port();
    let output = doctor(
        tmp.path(),
        &tmp.path().join("no-llama-server.exe"),
        port,
        "\"--fail-start\"",
        false,
    );
    assert!(!output.status.success());
    let out = String::from_utf8_lossy(&output.stdout);
    for line in [
        "[FAIL] models: no .gguf files",
        "[FAIL] engine: cannot run",
        "[FAIL] port:",
        "[FAIL] mcp 'm':",
        "fix: run `slimllm setup` to download a starter model",
        "fix: run `slimllm setup` to download it, or set [engine] command",
    ] {
        assert!(out.contains(line), "missing '{line}' in:\n{out}");
    }
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(err.contains("4 check(s) failed"), "{err}");
}
