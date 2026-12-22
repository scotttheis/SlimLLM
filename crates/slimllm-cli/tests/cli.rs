use std::process::{Command, Output};

fn run_cli(arguments: &[&str], rust_log: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .args(arguments)
        .env("RUST_LOG", rust_log)
        .output()
        .expect("slimllm should start")
}

#[test]
fn help_flag_prints_usage_for_slimllm() {
    let output = run_cli(&["--help"], "off");

    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("Usage: slimllm"), "{help}");
}

#[test]
fn version_flag_prints_binary_name_and_package_version() {
    let output = run_cli(&["--version"], "off");

    assert!(output.status.success());
    let version = String::from_utf8_lossy(&output.stdout);
    assert!(version.contains("slimllm 1.0.7"), "{version}");
}

#[test]
fn rust_log_filter_controls_info_startup_output() {
    let info_output = run_cli(&["--help"], "info");
    assert!(info_output.status.success());
    let info_help = String::from_utf8_lossy(&info_output.stdout);
    assert!(info_help.contains("Usage: slimllm"), "{info_help}");
    assert!(!info_help.contains("SlimLLM CLI starting"), "{info_help}");
    let info_logs = String::from_utf8_lossy(&info_output.stderr);
    assert!(info_logs.contains("SlimLLM CLI starting"), "{info_logs}");

    let warn_output = run_cli(&["--help"], "warn");
    assert!(warn_output.status.success());
    let warn_logs = String::from_utf8_lossy(&warn_output.stderr);
    assert!(!warn_logs.contains("SlimLLM CLI starting"), "{warn_logs}");
}

#[test]
fn token_create_list_revoke() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data dir");
    let config = tmp.path().join("slimllm.toml");
    std::fs::write(
        &config,
        format!(
            "config_version = 1\n[paths]\ndata_dir = '{}'\n",
            data.display()
        ),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_slimllm"))
            .arg("--config")
            .arg(&config)
            .args(args)
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };

    let (ok, out, _) = run(&["token", "list"]);
    assert!(ok && out.contains("No keys"), "{out}");

    let (ok, out, _) = run(&["token", "create", "--name", "game-pc"]);
    assert!(ok, "{out}");
    let key = out
        .split_whitespace()
        .find(|word| word.starts_with("sl-"))
        .expect("key printed")
        .to_owned();
    assert!(out.contains("slimllm stop` then `slimllm start"), "{out}");
    let file = std::fs::read_to_string(data.join("api_keys.txt")).unwrap();
    assert!(file.contains("# game-pc ") && file.contains(&key), "{file}");

    let (ok, out, _) = run(&["token", "list"]);
    assert!(
        ok && out.contains("game-pc") && out.contains("created"),
        "{out}"
    );
    assert!(!out.contains(&key), "list must never show keys");

    let (ok, _, err) = run(&["token", "create", "--name", "game-pc"]);
    assert!(!ok && err.contains("already exists"), "{err}");

    let (ok, out, _) = run(&["token", "revoke", "game-pc"]);
    assert!(ok && out.contains("Revoked"), "{out}");
    let file = std::fs::read_to_string(data.join("api_keys.txt")).unwrap();
    assert!(!file.contains(&key), "{file}");
    let (ok, _, err) = run(&["token", "revoke", "game-pc"]);
    assert!(!ok && err.contains("no key named"), "{err}");
}

#[test]
fn tui_refuses_a_bad_url_and_a_missing_terminal() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("slimllm.toml");
    std::fs::write(
        &config,
        format!(
            "config_version = 1\n[paths]\ndata_dir = '{}'\n",
            tmp.path().join("data").display()
        ),
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_slimllm"))
            .arg("--config")
            .arg(&config)
            .args(args)
            .env("RUST_LOG", "off")
            .env_remove("SLIMLLM_URL")
            .env_remove("SLIMLLM_KEY")
            .output()
            .expect("slimllm should start")
    };

    let output = run(&["tui", "--url", "https://example:1"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("https is not supported"), "{stderr}");

    // Output is piped here, so there is no terminal: a clear error, not a broken screen.
    let output = run(&["tui"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("needs an interactive terminal"), "{stderr}");
    assert!(
        output.stdout.is_empty(),
        "no escape codes written to a pipe"
    );
}
