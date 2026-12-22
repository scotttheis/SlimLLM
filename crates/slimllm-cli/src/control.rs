//! `slimllm start`, `stop` and `status`: the server running in the background. The work is
//! in `slimllm_core::engine::control` (shared with `slimllm mcp`); this prints it.

use anyhow::Context as _;
use slimllm_core::engine::control;

use crate::Ctx;

pub async fn start(ctx: &Ctx) -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
    let report = control::start(&ctx.config, ctx.config_path.as_deref(), &ctx.paths, &exe).await?;
    if report.already_running {
        println!(
            "SlimLLM is already running (pid {}) at {}",
            report.server_pid, report.api_url
        );
    } else {
        println!(
            "SlimLLM started in the background (pid {}). OpenAI-compatible API: {}",
            report.server_pid, report.api_url
        );
        println!("Engine log: {}", report.engine_log.display());
    }
    Ok(())
}

pub async fn stop(ctx: &Ctx) -> anyhow::Result<()> {
    let report = control::stop(&ctx.paths).await?;
    if !report.was_running {
        println!("SlimLLM is not running.");
        return Ok(());
    }
    if report.forced {
        eprintln!("The server did not stop within 15 s; it was force-stopped.");
    }
    println!("SlimLLM stopped.");
    Ok(())
}

pub async fn status(ctx: &Ctx) -> anyhow::Result<()> {
    let report = control::status(&ctx.paths).await?;
    if !report.running {
        println!("SlimLLM is not running.");
        println!("Engine log: {}", report.engine_log.display());
        return Ok(());
    }
    println!("SlimLLM is running.");
    if let Some(pid) = report.server_pid {
        println!("  Server PID:  {pid}");
    }
    match report.engine_pid {
        Some(pid) => println!("  Engine PID:  {pid}"),
        None => println!("  Engine PID:  (starting)"),
    }
    if let Some(port) = report.port {
        println!("  Port:        {port}");
    }
    if let Some(api) = &report.api_url {
        println!("  API:         {api}");
    }
    if !report.healthy {
        println!("  Engine:      not answering /health (starting or restarting)");
    } else if let Some(error) = &report.models_error {
        println!("  Model:       unknown ({error})");
    } else if report.active_models.is_empty() {
        println!(
            "  Model:       none loaded ({} available; the first request loads one)",
            report.available_models
        );
    } else {
        let active: Vec<String> = report
            .active_models
            .iter()
            .map(|m| format!("{} ({})", m.id, m.status.as_deref().unwrap_or("?")))
            .collect();
        println!("  Model:       {}", active.join(", "));
    }
    println!("  Engine log:  {}", report.engine_log.display());
    Ok(())
}
