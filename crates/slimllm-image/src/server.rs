//! One `sd-server` child process: start, wait until ready, watch, stop
//! (the image design notes, "Process start").

use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use slimllm_core::engine::log::{ERROR_LINES, LogSink, format_lines, pump};
use slimllm_core::engine::process;
use tokio::process::{Child, Command};

use crate::error::{ImageError, Result};
use crate::server_args::Launch;

/// How long the engine may take to answer `capabilities`.
const READY_LIMIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(100);
const STOP_LIMIT: Duration = Duration::from_secs(10);

pub struct ServerProcess {
    child: Child,
    port: u16,
    key: String,
    launch: Launch,
    sink: Arc<LogSink>,
}

impl ServerProcess {
    /// Starts the engine and returns once `GET /sdcpp/v1/capabilities` answers 200.
    pub async fn start(
        launch: Launch,
        key: String,
        log_file: &std::path::Path,
    ) -> Result<ServerProcess> {
        let sink = Arc::new(LogSink::default());
        sink.open_file(log_file)?;
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.args)
            .env("PATH", &launch.env_path)
            .current_dir(&launch.run_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        process::hide(&mut command);
        let mut child = command.spawn().map_err(|error| {
            ImageError::Engine(format!(
                "cannot start the picture engine '{}': {error}",
                launch.program.display()
            ))
        })?;
        if let Some(out) = child.stdout.take() {
            pump(out, Arc::clone(&sink));
        }
        if let Some(err) = child.stderr.take() {
            pump(err, Arc::clone(&sink));
        }
        let mut server = ServerProcess {
            port: launch.port,
            child,
            key,
            launch,
            sink,
        };
        server.wait_ready().await?;
        Ok(server)
    }

    async fn wait_ready(&mut self) -> Result<()> {
        // Never through a proxy: the engine is on this computer.
        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .map_err(|e| ImageError::Engine(format!("cannot set up the HTTP client: {e}")))?;
        let url = format!("{}/sdcpp/v1/capabilities", self.base_url());
        let started = Instant::now();
        loop {
            if !self.is_running() {
                // Let the log pumps drain what the process printed before it ended.
                tokio::time::sleep(POLL).await;
                return Err(self.failure("the picture engine stopped while starting"));
            }
            let answer = client
                .get(&url)
                .header("X-Api-Key", &self.key)
                .timeout(Duration::from_secs(5))
                .send()
                .await;
            if matches!(&answer, Ok(response) if response.status().as_u16() == 200) {
                return Ok(());
            }
            if started.elapsed() > READY_LIMIT {
                return Err(self.failure("the picture engine did not become ready in 60 s"));
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// The engine's last lines go to the log only (they can name folders), with the port hidden.
    fn failure(&self, what: &str) -> ImageError {
        let port = format!(":{}", self.port);
        let lines: Vec<String> = self
            .sink
            .last_lines(ERROR_LINES)
            .into_iter()
            .map(|line| line.replace(&port, ":<port>"))
            .collect();
        tracing::error!("{what}:\n{}", format_lines(&lines));
        ImageError::Engine(what.into())
    }

    /// `false` once the process has ended.
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    #[must_use]
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    #[must_use]
    pub fn launch(&self) -> &Launch {
        &self.launch
    }

    /// The newest engine log lines.
    #[must_use]
    pub fn last_log_lines(&self, count: usize) -> Vec<String> {
        self.sink.last_lines(count)
    }

    /// Kills the engine (it has no shutdown call and keeps nothing that matters on disk).
    pub async fn stop(mut self) -> Result<()> {
        if let Some(pid) = self.pid() {
            let mut pids = process::force_kill_tree(pid);
            pids.push(pid);
            process::wait_gone(&pids, STOP_LIMIT).await;
        }
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(STOP_LIMIT, self.child.wait()).await;
        Ok(())
    }
}
