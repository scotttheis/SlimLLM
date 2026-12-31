//! `slimllm serve`: runs the supervisor in the foreground. `slimllm start` runs this same
//! command hidden in the background.

use std::time::Duration;

use anyhow::bail;
use slimllm_core::engine::process::program_name;
use slimllm_core::engine::state::{
    RunState, live_state, read_state, remove_file_if_present, state_file, stop_request_file,
    write_state,
};
use slimllm_core::engine::{
    EngineStatus, EngineSupervisor, SupervisorOptions, local_base_url, prepare_launch,
};

use crate::Ctx;

pub async fn serve(ctx: &Ctx) -> anyhow::Result<()> {
    if let Some(state) = live_state(&ctx.paths) {
        bail!(
            "SlimLLM is already running (pid {}, {}); run `slimllm stop` first",
            state.serve_pid,
            state.base_url
        );
    }
    slimllm_core::engine::lease::ensure_free(&ctx.paths)?;
    ctx.paths.ensure_all()?;
    let stop_file = stop_request_file(&ctx.paths);
    remove_file_if_present(&stop_file);

    let engine = &ctx.config.engine;
    let spec = prepare_launch(&ctx.config, &ctx.paths)?;
    let options = SupervisorOptions::new(spec, &ctx.config, &ctx.paths);
    let base_url = local_base_url(&engine.host, engine.port);
    let mut state = RunState::new(
        std::process::id(),
        base_url.clone(),
        engine.port,
        options.log_path.clone(),
    );
    state.serve_name = std::env::current_exe()
        .ok()
        .and_then(|exe| program_name(&exe));
    state.engine_name = program_name(&options.program);
    // Written before starting so `slimllm stop` can find a server that is still starting.
    write_state(&ctx.paths, &state)?;
    let result = run(ctx, options, &mut state).await;
    // Another server may have written its own by now.
    if read_state(&ctx.paths).is_none_or(|now| now.serve_pid == state.serve_pid) {
        remove_file_if_present(&state_file(&ctx.paths));
    }
    remove_file_if_present(&stop_file);
    result
}

async fn run(ctx: &Ctx, options: SupervisorOptions, state: &mut RunState) -> anyhow::Result<()> {
    let log_path = options.log_path.clone();
    let mut supervisor = EngineSupervisor::new(options);
    eprintln!("Starting llama-server (log: {})", log_path.display());

    let shutdown = shutdown_signal();
    tokio::pin!(shutdown);
    // A Ctrl-C while starting drops the start future, whose child is killed on drop.
    // `slimllm stop` asks with the same file while the engine is still loading.
    let stop_file = stop_request_file(&ctx.paths);
    let interrupted = tokio::select! {
        started = supervisor.start() => { started?; false }
        () = &mut shutdown => true,
        () = appears(&stop_file) => true,
    };
    if interrupted {
        supervisor.stop().await;
        eprintln!("Stopped.");
        return Ok(());
    }
    println!(
        "SlimLLM is running. OpenAI-compatible API: {}/v1  (models folder: {})",
        state.base_url,
        ctx.paths.models_dir().display()
    );
    println!("Press Ctrl-C to stop.");

    let mut statuses = supervisor.subscribe();
    statuses.mark_changed();
    loop {
        tokio::select! {
            () = &mut shutdown => break,
            () = tokio::time::sleep(Duration::from_millis(300)) => {
                if stop_file.exists() {
                    break;
                }
                // Without its record nobody finds this server, and the next start fails.
                if state.engine_pid.is_some() && !state_file(&ctx.paths).exists() {
                    write_state(&ctx.paths, state)?;
                }
            }
            changed = statuses.changed() => {
                if changed.is_err() {
                    break;
                }
                let status = statuses.borrow_and_update().clone();
                match status {
                    EngineStatus::Running { pid } => {
                        state.engine_pid = Some(pid);
                        write_state(&ctx.paths, state)?;
                    }
                    EngineStatus::Crashed { code, .. } => {
                        eprintln!("llama-server exited unexpectedly (code {code:?}); restarting");
                    }
                    EngineStatus::Failed { code, last_log_lines } => {
                        bail!(
                            "llama-server keeps crashing (last exit code {code:?}); giving up. \
                             Last log lines:\n{}\nFull log: {}",
                            last_log_lines.join("\n"),
                            log_path.display()
                        );
                    }
                    EngineStatus::Stopped | EngineStatus::Starting => {}
                }
            }
        }
    }
    eprintln!("Stopping llama-server...");
    supervisor.stop().await;
    eprintln!("Stopped.");
    Ok(())
}

/// Resolves once `file` exists.
async fn appears(file: &std::path::Path) {
    while !file.exists() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Resolves on Ctrl-C, on closing the console window (Windows), or SIGTERM/SIGHUP (Unix).
/// A signal that cannot be registered (no console in background mode) just never fires.
async fn shutdown_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(windows)]
    let other = async {
        match tokio::signal::windows::ctrl_close() {
            Ok(mut close) => {
                close.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(unix)]
    let other = async {
        use tokio::signal::unix::{SignalKind, signal};
        match (
            signal(SignalKind::terminate()),
            signal(SignalKind::hangup()),
        ) {
            (Ok(mut term), Ok(mut hup)) => {
                tokio::select! {
                    _ = term.recv() => {}
                    _ = hup.recv() => {}
                }
            }
            _ => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        () = ctrl_c => {}
        () = other => {}
    }
}
