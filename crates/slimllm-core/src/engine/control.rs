//! The background server as data: list models, status, start and stop. Shared by the CLI
//! (`slimllm models/status/start/stop`) and the MCP server tools (task 6.4), which present
//! the same results differently.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::config::Config;
use crate::engine::models::chat_models;
use crate::engine::process::{
    force_kill_tree, hide_std, is_running_as, stop_inheriting_std_handles, wait_gone,
};
use crate::engine::state::{
    live_state, read_state, remove_file_if_present, state_file, stop_request_file,
};
use crate::engine::{ModelEntry, RouterClient, first_api_key, prepare_launch};
use crate::paths::AppPaths;
use crate::{Error, Result};

const SERVE_LOG: &str = "slimllm-serve.log";

/// Models from the running router (with file sizes from the folder), else the files.
#[derive(Clone, Debug, Serialize)]
pub struct ModelList {
    /// Where the list came from, for people: "running server at ..." or "folder ...".
    pub source: String,
    pub engine_running: bool,
    /// Favorites first (newest favorite first), as in the desktop app's picker.
    pub models: Vec<ModelEntry>,
    /// The ids the user hearted, newest first.
    pub favorites: Vec<String>,
}

pub async fn list_models(paths: &AppPaths) -> Result<ModelList> {
    let mut list = unsorted_models(paths).await?;
    let favorites = crate::favorites::Favorites::load(paths.data_dir());
    let kind = crate::favorites::FavoriteKind::Chat;
    favorites.sort(kind, &mut list.models, |m| &m.id);
    list.favorites = favorites.list(kind).to_vec();
    Ok(list)
}

async fn unsorted_models(paths: &AppPaths) -> Result<ModelList> {
    let models_dir = paths.models_dir();
    let Some(state) = live_state(paths) else {
        return Ok(ModelList {
            source: format!("folder {} (server not running)", models_dir.display()),
            engine_running: false,
            models: chat_models(paths),
            favorites: Vec::new(),
        });
    };
    let client = RouterClient::new(state.base_url.clone(), first_api_key(paths))?;
    let mut models = client.models().await?;
    // The router reports no file sizes; take them from the folder when ids match.
    let local = chat_models(paths);
    for entry in &mut models {
        entry.size_bytes = local
            .iter()
            .find(|file| file.id == entry.id)
            .and_then(|file| file.size_bytes);
    }
    Ok(ModelList {
        source: format!("running server at {}", state.base_url),
        engine_running: true,
        models,
        favorites: Vec::new(),
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct StatusReport {
    pub running: bool,
    pub server_pid: Option<u32>,
    /// `None` while the engine is starting.
    pub engine_pid: Option<u32>,
    pub port: Option<u16>,
    /// OpenAI-compatible API, e.g. `http://127.0.0.1:8080/v1`.
    pub api_url: Option<String>,
    /// `/health` answered 200.
    pub healthy: bool,
    /// Models that are not `unloaded`, with their router status.
    pub active_models: Vec<ModelEntry>,
    pub available_models: usize,
    /// Why the model list is missing, if it is.
    pub models_error: Option<String>,
    pub engine_log: PathBuf,
    /// GPU memory the engine and the model processes it started hold, in MiB; None when
    /// it is not running or this PC cannot tell.
    pub engine_vram_mb: Option<u32>,
}

pub async fn status(paths: &AppPaths) -> Result<StatusReport> {
    let Some(state) = live_state(paths) else {
        return Ok(StatusReport {
            running: false,
            server_pid: None,
            engine_pid: None,
            port: None,
            api_url: None,
            healthy: false,
            active_models: Vec::new(),
            available_models: 0,
            models_error: None,
            engine_log: paths.logs_dir().join("llama-server.log"),
            engine_vram_mb: None,
        });
    };
    let client = RouterClient::new(state.base_url.clone(), first_api_key(paths))?;
    let healthy = client.healthy().await;
    let (models, models_error) = if healthy {
        match client.models().await {
            Ok(models) => (models, None),
            Err(error) => (Vec::new(), Some(error.to_string())),
        }
    } else {
        (Vec::new(), None)
    };
    Ok(StatusReport {
        running: true,
        server_pid: Some(state.serve_pid),
        engine_pid: state.engine_pid,
        port: Some(state.port),
        api_url: Some(format!("{}/v1", state.base_url)),
        healthy,
        available_models: models.len(),
        active_models: models
            .into_iter()
            .filter(|m| m.status.as_deref().is_some_and(|s| s != "unloaded"))
            .collect(),
        models_error,
        engine_log: state.log_path,
        engine_vram_mb: engine_vram_mb(state.engine_pid).await,
    })
}

/// GPU memory held by the engine pid and everything it started, read off the async threads.
async fn engine_vram_mb(pid: Option<u32>) -> Option<u32> {
    let pid = pid?;
    tokio::task::spawn_blocking(move || {
        crate::gpu_memory::GpuMemory::read().map(|gpu| gpu.tree_mb(pid))
    })
    .await
    .ok()
    .flatten()
}

#[derive(Clone, Debug, Serialize)]
pub struct StartReport {
    pub already_running: bool,
    pub server_pid: u32,
    pub api_url: String,
    pub engine_log: PathBuf,
}

/// Starts `<exe> [--config <config_path>] serve` hidden in the background and waits until
/// the engine answers `/health`. `exe` is the slimllm program.
pub async fn start(
    config: &Config,
    config_path: Option<&Path>,
    paths: &AppPaths,
    exe: &Path,
) -> Result<StartReport> {
    crate::engine::lease::ensure_free(paths)?;
    if let Some(state) = live_state(paths) {
        return Ok(StartReport {
            already_running: true,
            server_pid: state.serve_pid,
            api_url: format!("{}/v1", state.base_url),
            engine_log: state.log_path,
        });
    }
    paths.ensure_all()?;
    // Shows config errors (such as a refused remote host) here instead of only in a log.
    prepare_launch(config, paths)?;

    let serve_log = paths.logs_dir().join(SERVE_LOG);
    let io = |what: &str, path: &Path, error: std::io::Error| {
        Error::Message(format!("cannot {what} '{}': {error}", path.display()))
    };
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&serve_log)
        .map_err(|e| io("open", &serve_log, e))?;
    let mut command = std::process::Command::new(exe);
    if let Some(path) = config_path {
        let path = std::path::absolute(path).map_err(|e| io("find", path, e))?;
        command.arg("--config").arg(path);
    }
    let log2 = log.try_clone().map_err(|e| io("open", &serve_log, e))?;
    command
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(log2)
        .stderr(log);
    hide_std(&mut command);
    stop_inheriting_std_handles();
    let mut child = command
        .spawn()
        .map_err(|error| Error::Message(format!("cannot start the background server: {error}")))?;
    let pid = child.id();

    let timeout = Duration::from_secs(config.engine.startup_timeout_secs + 15);
    let started = Instant::now();
    loop {
        if let Some(exit) = child.try_wait().map_err(|e| io("watch", exe, e))? {
            return Err(Error::Message(format!(
                "the background server stopped ({exit}) before it was ready. Last lines of {}:\n{}",
                serve_log.display(),
                tail(&serve_log, 20)
            )));
        }
        if let Some(state) = read_state(paths)
            && state.serve_pid == pid
            // Recorded right after the supervisor reports Running, so `status` shows it.
            && state.engine_pid.is_some()
            && RouterClient::new(state.base_url.clone(), None)?
                .healthy()
                .await
        {
            return Ok(StartReport {
                already_running: false,
                server_pid: pid,
                api_url: format!("{}/v1", state.base_url),
                engine_log: state.log_path,
            });
        }
        if started.elapsed() > timeout {
            // Wait until it is really gone, so a retry does not meet a dying server that
            // still holds the port and the video memory.
            let tree = force_kill_tree(pid);
            wait_gone(&tree, Duration::from_secs(10)).await;
            return Err(Error::Message(format!(
                "the server was not ready after {} s; stopped it. See {}",
                timeout.as_secs(),
                serve_log.display()
            )));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct StopReport {
    pub was_running: bool,
    /// The server did not stop within 15 s and was force-stopped.
    pub forced: bool,
}

/// Asks the background server to stop (a `stop.request` file), force-stopping it after
/// 15 s, and makes sure no engine is left.
pub async fn stop(paths: &AppPaths) -> Result<StopReport> {
    let Some(state) = read_state(paths) else {
        return Ok(StopReport {
            was_running: false,
            forced: false,
        });
    };
    let stop_file = stop_request_file(paths);
    let mut forced = false;
    // A PID now used by another program means the server is gone; never stop that program.
    if is_running_as(state.serve_pid, state.serve_name.as_deref()) {
        std::fs::write(&stop_file, b"stop\n").map_err(|error| {
            Error::Message(format!("cannot write '{}': {error}", stop_file.display()))
        })?;
        if !wait_gone(&[state.serve_pid], Duration::from_secs(15)).await {
            forced = true;
            let tree = force_kill_tree(state.serve_pid);
            wait_gone(&tree, Duration::from_secs(10)).await;
        }
    }
    // The server normally stops the engine itself; this catches a server that was killed.
    if let Some(engine) = state.engine_pid
        && is_running_as(engine, state.engine_name.as_deref())
        && !wait_gone(&[engine], Duration::from_secs(5)).await
    {
        let tree = force_kill_tree(engine);
        if !wait_gone(&tree, Duration::from_secs(5)).await {
            return Err(Error::Message(format!(
                "llama-server (pid {engine}) is still running and could not be stopped"
            )));
        }
    }
    remove_file_if_present(&state_file(paths));
    remove_file_if_present(&stop_file);
    Ok(StopReport {
        was_running: true,
        forced,
    })
}

fn tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}
