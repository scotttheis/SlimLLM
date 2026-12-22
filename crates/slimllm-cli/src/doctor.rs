//! `slimllm doctor` (task 7.1): checks this installation and says how to fix what is wrong.
//! Each check prints OK, WARN or FAIL with a plain-language fix; any FAIL makes the command
//! fail.

use std::process::Stdio;
use std::time::Duration;

use slimllm_core::config::config_file_path;
use slimllm_core::engine::process::hide;
use slimllm_core::engine::state::live_state;
use slimllm_core::engine::{api_keys, is_loopback_host, scan_models_dir};
use slimllm_mcp::client::{ClientHooks, McpManager, ServerStatus};

use crate::Ctx;

#[cfg(feature = "audio")]
#[path = "doctor_audio.rs"]
mod doctor_audio;

#[cfg(feature = "voice")]
#[path = "doctor_voice.rs"]
mod doctor_voice;

#[path = "doctor_images.rs"]
mod doctor_images;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Ok,
    Warn,
    Fail,
}

struct Report {
    failed: usize,
    warned: usize,
}

impl Report {
    fn line(&mut self, level: Level, what: &str, detail: &str, fix: &str) {
        let tag = match level {
            Level::Ok => "OK  ",
            Level::Warn => "WARN",
            Level::Fail => "FAIL",
        };
        println!("[{tag}] {what}: {detail}");
        if level != Level::Ok && !fix.is_empty() {
            println!("       fix: {fix}");
        }
        match level {
            Level::Fail => self.failed += 1,
            Level::Warn => self.warned += 1,
            Level::Ok => {}
        }
    }
}

/// `quick`: Audio model files are checked by size only (no SHA-256), so the check takes
/// seconds instead of minutes; MCP `doctor` uses it unless asked for the full check.
pub async fn doctor(ctx: &Ctx, quick: bool) -> anyhow::Result<()> {
    let mut report = Report {
        failed: 0,
        warned: 0,
    };
    let engine = &ctx.config.engine;

    // 1. Config: it loaded (otherwise this command would have stopped with the error).
    match config_file_path(ctx.config_path.as_deref()) {
        Some(path) if path.exists() => {
            report.line(
                Level::Ok,
                "config",
                &format!("{} is valid", path.display()),
                "",
            );
        }
        Some(path) => report.line(
            Level::Warn,
            "config",
            &format!("no file at {}; using built-in defaults", path.display()),
            "copy config/slimllm.example.toml there and adjust it (models_dir, engine command)",
        ),
        None => report.line(
            Level::Warn,
            "config",
            "no config folder found; using defaults",
            "",
        ),
    }

    // 2. Models.
    let models_dir = ctx.paths.models_dir();
    match scan_models_dir(models_dir) {
        Ok(models) if !models.is_empty() => report.line(
            Level::Ok,
            "models",
            &format!("{} model(s) in {}", models.len(), models_dir.display()),
            "",
        ),
        Ok(_) => report.line(
            Level::Fail,
            "models",
            &format!("no .gguf files in {}", models_dir.display()),
            "run `slimllm setup` to download a starter model, put .gguf files there, or set [engine] models_dir",
        ),
        Err(error) => report.line(
            Level::Fail,
            "models",
            &error.to_string(),
            "run `slimllm setup` (it makes the folder), or set [engine] models_dir to an existing folder",
        ),
    }

    // 3. Engine program.
    let program = slimllm_core::setup::engine_program(
        &engine.command,
        &ctx.paths,
        slimllm_core::setup::parts(),
    );
    let command = program.display().to_string();
    match program_output(&command, &["--version"]).await {
        Ok(text) => {
            let version = text
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim();
            report.line(
                Level::Ok,
                "engine",
                &format!("{command} runs ({version})"),
                "",
            );
        }
        Err(error) => report.line(
            Level::Fail,
            "engine",
            &format!("cannot run {command} --version: {error}"),
            "run `slimllm setup` to download it, or set [engine] command to the full path of llama-server",
        ),
    }

    let missing = slimllm_core::setup::missing_runtime();
    if let Some(help) = slimllm_core::setup::runtime_help(&missing) {
        report.line(
            Level::Fail,
            "runtime",
            &help,
            "install it, then run doctor again",
        );
    }

    // 4. GPU.
    let gpu_args = ["--query-gpu=name,memory.total", "--format=csv,noheader"];
    let gpu_output = program_output("nvidia-smi", &gpu_args).await;
    #[cfg(feature = "audio")]
    let gpu_visible = matches!(&gpu_output, Ok(text) if !text.trim().is_empty());
    match gpu_output {
        Ok(text) if !text.trim().is_empty() => {
            let gpus: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            report.line(Level::Ok, "gpu", &gpus.join("; "), "");
        }
        _ => report.line(
            Level::Warn,
            "gpu",
            "nvidia-smi found no NVIDIA GPU",
            "install the NVIDIA driver; without a GPU llama-server runs on the CPU (much slower)",
        ),
    }

    #[cfg(feature = "audio")]
    doctor_audio::check(ctx, &mut report, gpu_visible, quick).await;
    #[cfg(not(feature = "audio"))]
    let _ = quick;

    #[cfg(feature = "voice")]
    doctor_voice::check(ctx, &mut report);

    doctor_images::check(ctx, &mut report).await;

    // 5. Data folder.
    let data_dir = ctx.paths.data_dir();
    let probe = data_dir.join("doctor-write-test.tmp");
    let writable = ctx
        .paths
        .ensure_all()
        .map_err(|e| e.to_string())
        .and_then(|()| std::fs::write(&probe, b"ok").map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&probe);
    match writable {
        Ok(()) => report.line(
            Level::Ok,
            "data folder",
            &format!("{} is writable", data_dir.display()),
            "",
        ),
        Err(error) => report.line(
            Level::Fail,
            "data folder",
            &format!("cannot write in {}: {error}", data_dir.display()),
            "set [paths] data_dir to a folder you can write to",
        ),
    }

    // 6. Port.
    let host = engine.host.as_str();
    if let Some(state) = live_state(&ctx.paths) {
        let detail = format!(
            "{} is used by the running SlimLLM engine (pid {})",
            state.port, state.serve_pid
        );
        report.line(Level::Ok, "port", &detail, "");
    } else {
        let bind_host = host.split(',').next().unwrap_or("127.0.0.1").trim();
        match std::net::TcpListener::bind((bind_host, engine.port)) {
            Ok(_) => report.line(
                Level::Ok,
                "port",
                &format!("{bind_host}:{} is free", engine.port),
                "",
            ),
            Err(error) => report.line(
                Level::Fail,
                "port",
                &format!("cannot use {bind_host}:{}: {error}", engine.port),
                "another program uses this port: stop it, or set [engine] port to a free one",
            ),
        }
    }

    // 7. Remote access needs a key.
    if is_loopback_host(host) {
        report.line(
            Level::Ok,
            "access",
            "the engine listens on this computer only",
            "",
        );
    } else if !engine.allow_remote {
        report.line(
            Level::Fail,
            "access",
            &format!("host {host} is not local but allow_remote is false"),
            "set [engine] allow_remote = true (with an API key), or host = \"127.0.0.1\"",
        );
    } else {
        let keys = api_keys(&ctx.paths).len();
        if keys == 0 {
            report.line(
                Level::Fail,
                "access",
                "remote access is on but the key file has no keys",
                "run `slimllm token create --name <name>`",
            );
        } else {
            let detail = format!("remote access on {host} with {keys} API key(s)");
            report.line(Level::Ok, "access", &detail, "");
        }
    }

    // 8. MCP servers.
    let entries: Vec<_> = ctx
        .config
        .mcp
        .iter()
        .filter(|e| e.enabled)
        .cloned()
        .collect();
    if entries.is_empty() {
        report.line(Level::Ok, "mcp", "no [[mcp]] servers enabled", "");
    } else {
        let (manager, _events) =
            McpManager::start(&entries, ctx.paths.logs_dir(), ClientHooks::default()).await;
        for server in manager.servers().await {
            let what = format!("mcp '{}'", server.name);
            match &server.status {
                ServerStatus::Ready => {
                    let detail = format!("starts and lists {} tool(s)", server.tools.len());
                    report.line(Level::Ok, &what, &detail, "");
                }
                ServerStatus::Failed(why) => report.line(
                    Level::Fail,
                    &what,
                    why,
                    "check its command, args and environment variables in [[mcp]], or set enabled = false",
                ),
                other => report.line(Level::Warn, &what, &format!("{other:?}"), ""),
            }
        }
        manager.shutdown().await;
    }

    println!();
    if report.failed > 0 {
        anyhow::bail!(
            "{} check(s) failed, {} warning(s)",
            report.failed,
            report.warned
        );
    }
    if report.warned > 0 {
        println!("All checks passed, with {} warning(s).", report.warned);
    } else {
        println!("All checks passed.");
    }
    Ok(())
}

/// Runs a program hidden, with a time limit, and returns its stdout (stderr if stdout is
/// empty; some programs print their version there).
async fn program_output(program: &str, args: &[&str]) -> Result<String, String> {
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    hide(&mut command);
    let output = tokio::time::timeout(Duration::from_secs(20), command.output())
        .await
        .map_err(|_| "it did not finish within 20 s".to_owned())?
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!("it exited with {}", output.status));
    }
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if stdout.trim().is_empty() {
        Ok(String::from_utf8_lossy(&output.stderr).into_owned())
    } else {
        Ok(stdout)
    }
}
