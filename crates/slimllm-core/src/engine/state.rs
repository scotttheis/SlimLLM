//! The PID file of a running `slimllm serve` (foreground or started by `slimllm start`),
//! and the stop-request file `slimllm stop` uses to ask it to shut down.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::process;
use crate::paths::AppPaths;
use crate::{Error, Result};

const FORMAT_VERSION: u32 = 1;

/// Contents of the PID file (`<data dir>/run-state.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunState {
    pub format_version: u32,
    /// PID of the `slimllm serve` process that supervises the engine.
    pub serve_pid: u32,
    /// PID of llama-server; changes when the supervisor restarts it.
    pub engine_pid: Option<u32>,
    /// URL a client on this computer uses, e.g. `http://127.0.0.1:8080`.
    pub base_url: String,
    pub port: u16,
    pub log_path: PathBuf,
    /// Program names (see [`process::program_name`]) of the serve process and the engine, so
    /// a PID the OS has since reused for another program is never trusted or stopped.
    #[serde(default)]
    pub serve_name: Option<String>,
    #[serde(default)]
    pub engine_name: Option<String>,
}

impl RunState {
    #[must_use]
    pub fn new(serve_pid: u32, base_url: String, port: u16, log_path: PathBuf) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            serve_pid,
            engine_pid: None,
            base_url,
            port,
            log_path,
            serve_name: None,
            engine_name: None,
        }
    }
}

#[must_use]
pub fn state_file(paths: &AppPaths) -> PathBuf {
    paths.data_dir().join("run-state.json")
}

#[must_use]
pub fn stop_request_file(paths: &AppPaths) -> PathBuf {
    paths.data_dir().join("stop.request")
}

/// Writes the state atomically (temp file, then rename).
pub fn write_state(paths: &AppPaths, state: &RunState) -> Result<()> {
    let path = state_file(paths);
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(state)
        .map_err(|error| Error::Message(format!("cannot encode run state: {error}")))?;
    fs::write(&tmp, text)
        .and_then(|()| fs::rename(&tmp, &path))
        .map_err(|error| Error::Message(format!("cannot write '{}': {error}", path.display())))
}

/// Reads the state file; `None` if it does not exist or cannot be parsed.
#[must_use]
pub fn read_state(paths: &AppPaths) -> Option<RunState> {
    let text = fs::read_to_string(state_file(paths)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn remove_file_if_present(path: &Path) {
    let _ = fs::remove_file(path);
}

/// The state of a `serve` process that is still alive. A state file left by a process that
/// no longer exists (or whose PID now belongs to another program) is stale and is removed.
#[must_use]
pub fn live_state(paths: &AppPaths) -> Option<RunState> {
    let state = read_state(paths)?;
    if process::is_running_as(state.serve_pid, state.serve_name.as_deref()) {
        Some(state)
    } else {
        remove_file_if_present(&state_file(paths));
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{RunState, live_state, read_state, state_file, write_state};
    use crate::paths::AppPaths;

    #[test]
    fn state_round_trips_and_garbage_reads_as_none() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_roots(tmp.path().into(), tmp.path().join("d d"), None);
        paths.ensure_all().unwrap();
        assert_eq!(read_state(&paths), None);

        let mut state = RunState::new(1, "http://127.0.0.1:8080".into(), 8080, "x.log".into());
        state.engine_pid = Some(2);
        write_state(&paths, &state).unwrap();
        assert_eq!(read_state(&paths), Some(state));

        std::fs::write(state_file(&paths), "not json").unwrap();
        assert_eq!(read_state(&paths), None);
    }

    #[test]
    fn pid_reused_by_another_program_is_stale() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_roots(tmp.path().into(), tmp.path().join("d"), None);
        paths.ensure_all().unwrap();
        // This test process is alive; only its name tells it apart from a real server.
        let mut state = RunState::new(std::process::id(), "http://x".into(), 1, "x.log".into());
        write_state(&paths, &state).unwrap();
        assert!(
            live_state(&paths).is_some(),
            "no name recorded: liveness decides"
        );

        state.serve_name = Some("surely-not-this-program".into());
        write_state(&paths, &state).unwrap();
        if cfg!(any(windows, target_os = "linux")) {
            assert_eq!(live_state(&paths), None);
            assert!(!state_file(&paths).exists(), "stale file is removed");
        }
    }

    #[test]
    fn state_without_program_names_still_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_roots(tmp.path().into(), tmp.path().join("d"), None);
        paths.ensure_all().unwrap();
        std::fs::write(
            state_file(&paths),
            r#"{"format_version":1,"serve_pid":5,"engine_pid":null,"base_url":"u","port":1,"log_path":"l"}"#,
        )
        .unwrap();
        let state = read_state(&paths).unwrap();
        assert_eq!((state.serve_name, state.engine_name), (None, None));
    }
}
