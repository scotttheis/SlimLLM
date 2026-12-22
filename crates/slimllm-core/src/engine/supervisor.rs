//! Starts llama-server hidden, waits until it is ready, restarts it after a crash and stops
//! it cleanly.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::process::{Child, Command};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::args::LaunchSpec;
use super::log::{ERROR_LINES, LogSink, format_lines, pump};
use super::process;
use crate::config::Config;
use crate::paths::AppPaths;
use crate::{Error, Result};

#[path = "supervisor_run.rs"]
mod run;
use run::{monitor, start_ready};

/// How the supervisor runs the engine. Build it with [`SupervisorOptions::new`]; tests
/// shorten the delays.
#[derive(Clone, Debug)]
pub struct SupervisorOptions {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// `GET` this URL; HTTP 200 means ready (503 or a refused connection means not yet).
    pub health_url: String,
    pub log_path: PathBuf,
    pub startup_timeout: Duration,
    /// Restarts after crashes before giving up; the count resets after `stable_after`.
    pub max_restarts: u32,
    /// Delay before the first restart; doubles for each further one.
    pub restart_delay: Duration,
    pub stable_after: Duration,
    /// Time allowed for a graceful exit before force-killing.
    pub stop_grace: Duration,
}

impl SupervisorOptions {
    #[must_use]
    pub fn new(spec: LaunchSpec, config: &Config, paths: &AppPaths) -> Self {
        Self {
            program: spec.program,
            args: spec.args,
            health_url: format!(
                "{}/health",
                local_base_url(&config.engine.host, config.engine.port)
            ),
            log_path: paths.logs_dir().join("llama-server.log"),
            startup_timeout: Duration::from_secs(config.engine.startup_timeout_secs),
            max_restarts: 3,
            restart_delay: Duration::from_secs(1),
            stable_after: Duration::from_secs(60),
            stop_grace: Duration::from_secs(5),
        }
    }
}

/// Base URL (`http://addr:port`) a client on this computer uses to reach the engine bound
/// to `host`. Wildcard binds are reached through loopback.
#[must_use]
pub fn local_base_url(host: &str, port: u16) -> String {
    let first = host.split(',').next().unwrap_or("").trim();
    let addr = match first {
        "" | "0.0.0.0" => "127.0.0.1".to_owned(),
        "::" | "[::]" => "[::1]".to_owned(),
        other if other.contains(':') && !other.starts_with('[') => format!("[{other}]"),
        other => other.to_owned(),
    };
    format!("http://{addr}:{port}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineStatus {
    Stopped,
    Starting,
    Running {
        pid: u32,
    },
    /// Exited unexpectedly; a restart is pending.
    Crashed {
        code: Option<i32>,
        last_log_lines: Vec<String>,
    },
    /// Could not start, or crashed more often than allowed; stays down.
    Failed {
        code: Option<i32>,
        last_log_lines: Vec<String>,
    },
}

pub struct EngineSupervisor {
    options: Arc<SupervisorOptions>,
    log: Arc<LogSink>,
    status: Arc<watch::Sender<EngineStatus>>,
    monitor: Option<(JoinHandle<()>, oneshot::Sender<()>)>,
}

impl EngineSupervisor {
    #[must_use]
    pub fn new(options: SupervisorOptions) -> Self {
        Self {
            options: Arc::new(options),
            log: Arc::new(LogSink::default()),
            status: Arc::new(watch::Sender::new(EngineStatus::Stopped)),
            monitor: None,
        }
    }

    /// Starts the engine and waits until `/health` answers 200. On failure the error
    /// includes the last log lines and the status becomes `Failed`.
    pub async fn start(&mut self) -> Result<()> {
        if self
            .monitor
            .as_ref()
            .is_some_and(|(task, _)| !task.is_finished())
        {
            return Err(Error::Message("the engine is already running".into()));
        }
        self.log.open_file(&self.options.log_path)?;
        // Otherwise another server on the port would answer /health and look like our engine
        // being ready, while ours fails to bind and "crashes" in a loop.
        if port_in_use(&self.options.health_url).await {
            return Err(Error::Message(format!(
                "something is already listening at {}; another server (perhaps another \
                 llama-server or SlimLLM) uses this port. Stop it or change engine.port",
                self.options.health_url
            )));
        }
        self.status.send_replace(EngineStatus::Starting);
        let run = match start_ready(&self.options, &self.log).await {
            Ok(run) => run,
            Err(failure) => {
                self.status.send_replace(EngineStatus::Failed {
                    code: failure.code,
                    last_log_lines: self.log.last_lines(ERROR_LINES),
                });
                return Err(failure.error);
            }
        };
        self.status
            .send_replace(EngineStatus::Running { pid: run.pid });
        let (stop_tx, stop_rx) = oneshot::channel();
        let task = tokio::spawn(monitor(
            self.options.clone(),
            self.log.clone(),
            self.status.clone(),
            run,
            stop_rx,
        ));
        self.monitor = Some((task, stop_tx));
        Ok(())
    }

    /// Stops the engine: graceful request, then force kill after `stop_grace`.
    pub async fn stop(&mut self) {
        if let Some((task, stop_tx)) = self.monitor.take() {
            let _ = stop_tx.send(());
            let _ = task.await;
        }
        self.status.send_replace(EngineStatus::Stopped);
    }

    #[must_use]
    pub fn status(&self) -> EngineStatus {
        self.status.borrow().clone()
    }

    /// Receives every status change (for waiting on a crash or failure).
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<EngineStatus> {
        self.status.subscribe()
    }

    #[must_use]
    pub fn log_path(&self) -> &std::path::Path {
        &self.options.log_path
    }

    #[must_use]
    pub fn last_log_lines(&self, count: usize) -> Vec<String> {
        self.log.last_lines(count)
    }
}

struct Running {
    child: Child,
    pid: u32,
    pumps: Vec<JoinHandle<()>>,
}

impl Running {
    /// Waits briefly for the output readers to reach end of stream so the last lines are in
    /// the log. Bounded, because a grandchild may still hold the pipe open.
    async fn drain(&mut self) {
        for pump in self.pumps.drain(..) {
            let _ = tokio::time::timeout(Duration::from_secs(1), pump).await;
        }
    }

    async fn stop(mut self, grace: Duration) {
        let mut tree = vec![self.pid];
        if !process::request_exit(self.pid) {
            // Windows: no graceful signal exists; kill the whole tree (router and children).
            tree = tokio::task::spawn_blocking(move || process::force_kill_tree(tree[0]))
                .await
                .unwrap_or_else(|_| vec![self.pid]);
        }
        if tokio::time::timeout(grace, self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
        // Model children may still be releasing GPU memory; "stopped" means all are gone.
        if !process::wait_gone(&tree, grace).await {
            let remaining = tree.clone();
            let _ = tokio::task::spawn_blocking(move || {
                // Last resort after the graceful stop; nothing is left to wait for.
                for pid in remaining {
                    let _ = process::force_kill_tree(pid);
                }
            })
            .await;
        }
        self.drain().await;
    }
}

/// True when anything accepts a connection at `url`'s address (any HTTP answer, or a
/// connection that opens but then fails). Only a failed connect counts as free. Windows
/// retries a refused loopback connect for about 2 s, so the connect limit is longer than that.
async fn port_in_use(url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(6))
        .build()
    else {
        return false;
    };
    match client.get(url).send().await {
        Ok(_) => true,
        Err(error) => !error.is_connect(),
    }
}

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod tests;
