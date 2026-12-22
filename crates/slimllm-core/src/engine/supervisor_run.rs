//! Spawning the engine process, waiting until it answers and watching it.

use super::*;

pub(super) struct StartFailure {
    pub(super) error: Error,
    pub(super) code: Option<i32>,
}

pub(super) fn spawn(options: &SupervisorOptions, log: &Arc<LogSink>) -> Result<Running> {
    log.push(&format!(
        "--- slimllm: starting {} {} ---",
        options.program.display(),
        options
            .args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    ));
    let mut command = Command::new(&options.program);
    command
        .args(&options.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    process::hide(&mut command);
    let mut child = command.spawn().map_err(|error| {
        Error::Message(format!(
            "cannot start the engine '{}': {error}. Check engine.command in the config",
            options.program.display()
        ))
    })?;
    let pid = child
        .id()
        .ok_or_else(|| Error::Message("the engine exited immediately".into()))?;
    log.push(&format!("--- slimllm: engine pid {pid} ---"));
    let mut pumps = Vec::new();
    if let Some(out) = child.stdout.take() {
        pumps.push(pump(out, log.clone()));
    }
    if let Some(err) = child.stderr.take() {
        pumps.push(pump(err, log.clone()));
    }
    Ok(Running { child, pid, pumps })
}

pub(super) async fn start_ready(
    options: &SupervisorOptions,
    log: &Arc<LogSink>,
) -> std::result::Result<Running, StartFailure> {
    let mut run = spawn(options, log).map_err(|error| StartFailure { error, code: None })?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .map_err(|error| StartFailure {
            error: Error::Message(format!("cannot create HTTP client: {error}")),
            code: None,
        })?;
    let deadline = Instant::now() + options.startup_timeout;
    loop {
        if let Ok(Some(exit)) = run.child.try_wait() {
            run.drain().await;
            return Err(StartFailure {
                error: Error::Message(format!(
                    "the engine exited before it was ready ({exit}). Last log lines:\n{}",
                    format_lines(&log.last_lines(ERROR_LINES))
                )),
                code: exit.code(),
            });
        }
        // Refused connections and 503 both mean "not ready yet".
        if let Ok(response) = client.get(&options.health_url).send().await
            && response.status() == reqwest::StatusCode::OK
        {
            return Ok(run);
        }
        if Instant::now() >= deadline {
            run.stop(Duration::from_secs(2)).await;
            return Err(StartFailure {
                error: Error::Message(format!(
                    "the engine was not ready after {} s ({} did not answer 200). Last log lines:\n{}",
                    options.startup_timeout.as_secs(),
                    options.health_url,
                    format_lines(&log.last_lines(ERROR_LINES))
                )),
                code: None,
            });
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Watches the running engine until a stop request (or the supervisor is dropped).
pub(super) async fn monitor(
    options: Arc<SupervisorOptions>,
    log: Arc<LogSink>,
    status: Arc<watch::Sender<EngineStatus>>,
    mut run: Running,
    mut stop_rx: oneshot::Receiver<()>,
) {
    let mut failures = 0u32;
    loop {
        let started = Instant::now();
        let exit = tokio::select! {
            _ = &mut stop_rx => {
                run.stop(options.stop_grace).await;
                status.send_replace(EngineStatus::Stopped);
                return;
            }
            exit = run.child.wait() => exit,
        };
        run.drain().await;
        if started.elapsed() >= options.stable_after {
            failures = 0;
        }
        let mut code = exit.ok().and_then(|exit| exit.code());
        log.push(&format!(
            "--- slimllm: engine exited unexpectedly (code {code:?}) ---"
        ));
        loop {
            let last_log_lines = log.last_lines(ERROR_LINES);
            if failures >= options.max_restarts {
                log.push("--- slimllm: too many crashes; giving up ---");
                status.send_replace(EngineStatus::Failed {
                    code,
                    last_log_lines,
                });
                return;
            }
            status.send_replace(EngineStatus::Crashed {
                code,
                last_log_lines,
            });
            let delay = options.restart_delay * 2u32.saturating_pow(failures);
            failures += 1;
            let restarted = tokio::select! {
                _ = &mut stop_rx => {
                    status.send_replace(EngineStatus::Stopped);
                    return;
                }
                restarted = async {
                    tokio::time::sleep(delay).await;
                    start_ready(&options, &log).await
                } => restarted,
            };
            match restarted {
                Ok(new_run) => {
                    run = new_run;
                    status.send_replace(EngineStatus::Running { pid: run.pid });
                    break;
                }
                Err(failure) => {
                    log.push(&format!(
                        "--- slimllm: restart failed: {} ---",
                        failure.error
                    ));
                    code = failure.code;
                }
            }
        }
    }
}
