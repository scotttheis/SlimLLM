//! An engine that runs without its record (`run-state.json` was lost): it is found by its
//! port and gets a new record, so that it can be used and stopped as before.

use std::path::Path;

use crate::config::Config;
use crate::engine::process::{process_name, run_quiet};
use crate::engine::state::{RunState, live_state, write_state};
use crate::engine::{RouterClient, first_api_key, local_base_url};
use crate::paths::AppPaths;

const ENGINE: &str = "llama-server";

/// Writes a record for the engine at the configured port, if there is one without.
pub async fn adopt(config: &Config, paths: &AppPaths) {
    if live_state(paths).is_some() {
        return;
    }
    let (host, port) = (&config.engine.host, config.engine.port);
    let base = local_base_url(host, port);
    let Ok(client) = RouterClient::new(base.clone(), first_api_key(paths)) else {
        return;
    };
    // Only a router of ours gives its models for our key.
    if !client.healthy().await || client.models().await.is_err() {
        return;
    }
    let found = tokio::task::spawn_blocking(move || listener(port)).await;
    let Some(pid) = found.ok().flatten() else {
        return;
    };
    let name = process_name(pid);
    if name.as_deref() != Some(ENGINE) {
        return;
    }
    // One started from another data folder belongs to somebody else: stopping it here would
    // take it away from them.
    let line = tokio::task::spawn_blocking(move || command_line(pid)).await;
    let line = line.ok().flatten().unwrap_or_default();
    if !names_file(&line, &paths.presets_file()) {
        return;
    }
    let log = paths.logs_dir().join("llama-server.log");
    // The server that watches over it, if it still lives, sees the same stop request, so the
    // engine stands for both.
    let mut state = RunState::new(pid, base, port, log);
    state.engine_pid = Some(pid);
    state.serve_name.clone_from(&name);
    state.engine_name = name;
    match write_state(paths, &state) {
        Ok(()) => tracing::info!(pid, "found the running engine again"),
        Err(error) => tracing::warn!("cannot record the running engine: {error}"),
    }
}

/// How the process was started.
fn command_line(pid: u32) -> Option<String> {
    let out = if cfg!(windows) {
        let ask = format!("(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').CommandLine");
        run_quiet(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", &ask],
        )?
    } else {
        run_quiet("ps", &["-ww", "-o", "args=", "-p", &pid.to_string()])?
    };
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether `file` is one of the words of the command.
fn names_file(line: &str, file: &Path) -> bool {
    let same = |text: &str| {
        let text = text.replace('\\', "/");
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text
        }
    };
    let (line, file) = (same(line), same(&file.to_string_lossy()));
    line.match_indices(&file).any(|(at, _)| {
        let edge = |c: Option<char>| c.is_none_or(|c| c == '"' || c.is_whitespace());
        edge(line[..at].chars().next_back()) && edge(line[at + file.len()..].chars().next())
    })
}

/// The process that listens on `port` of this computer.
fn listener(port: u16) -> Option<u32> {
    if cfg!(windows) {
        let out = run_quiet("netstat", &["-ano", "-p", "TCP"])?;
        from_netstat(&String::from_utf8_lossy(&out.stdout), port)
    } else {
        let out = run_quiet("lsof", &["-t", &format!("-iTCP:{port}"), "-sTCP:LISTEN"])?;
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines().next()?.trim().parse().ok()
    }
}

/// The words of `netstat` differ by language, but only a listening port has another side of
/// `0.0.0.0:0`.
fn from_netstat(text: &str, port: u16) -> Option<u32> {
    let port = format!(":{port}");
    text.lines().find_map(|line| {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let [_, own, other, .., pid] = parts[..] else {
            return None;
        };
        (own.ends_with(&port) && other == "0.0.0.0:0").then(|| pid.parse().ok())?
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{command_line, from_netstat, names_file};

    #[test]
    fn only_an_engine_of_this_data_folder_is_ours() {
        let line =
            r#""E:\x\llama-server.exe" --models-preset C:\Us\slimllm\presets.ini --port 8080"#;
        assert!(names_file(line, Path::new(r"C:\Us\slimllm\presets.ini")));
        assert!(!names_file(line, Path::new(r"C:\Temp\slimllm\presets.ini")));
        assert!(!names_file(line, Path::new(r"Us\slimllm\presets.ini")));
        assert!(!names_file("", Path::new(r"C:\Us\slimllm\presets.ini")));
        let own = command_line(std::process::id()).expect("its command");
        assert!(own.contains("slimllm"), "{own}");
    }

    #[test]
    fn the_listening_process_is_found_by_its_port() {
        let text = "\r\nActive Connections\r\n\r\n  Proto  Local Address  Foreign Address  State  PID\r\n\
            \x20 TCP    127.0.0.1:18080   0.0.0.0:0        LISTENING    7\r\n\
            \x20 TCP    127.0.0.1:8080    127.0.0.1:5000   ESTABLISHED  8\r\n\
            \x20 TCP    127.0.0.1:8080    0.0.0.0:0        ABH\u{d6}REN  37800\r\n";
        assert_eq!(from_netstat(text, 8080), Some(37800));
        assert_eq!(from_netstat(text, 8081), None);
    }
}
