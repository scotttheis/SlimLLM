//! `slimllm audio ...`: Audio model management, saved-book export and GPU-lease commands.

use std::path::PathBuf;

use anyhow::{Context as _, bail};
use clap::{Args, Subcommand};
use slimllm_audio::convert::{self, ConvertReport};
use slimllm_audio::lease::{self as gpu, GpuProbe as _};
use slimllm_core::engine::lease as lease_file;

use crate::Ctx;

#[derive(Debug, Args)]
pub struct AudioArgs {
    #[command(subcommand)]
    pub command: AudioCommand,
}

#[derive(Debug, Subcommand)]
pub enum AudioCommand {
    /// Convert PyTorch pickle files (.pt, .pth) to safetensors, once. Give one file or a
    /// folder. Results go to `<models_dir>/converted/`; the originals are never changed.
    Convert {
        /// A .pt/.pth file, or a folder searched for them.
        path: PathBuf,
    },
    /// List the speech models: which are ready, and what is missing for the others.
    Models,
    /// Speak one line of text into a .wav file with a speech model.
    Say(Box<crate::audio_say::SayArgs>),
    /// Export the done lines of a saved book to MP3 or M4B.
    Export {
        /// Saved book name from `[audio] books_dir`.
        book: String,
        /// Destination audio file; an existing destination may be replaced.
        out: PathBuf,
        /// Output format (otherwise use the extension or `[audio] export_format`).
        #[arg(long, value_enum)]
        format: Option<crate::audio_export::ExportFormatArg>,
    },
    /// Who holds the GPU (Audio or Chat), and how much VRAM is in use.
    Status,
    /// Give the GPU back: delete the lease and start the chat engine again if it was running.
    /// A lease whose owner has crashed is removed on its own; use `--force` only to release
    /// one whose owner is still running.
    Release {
        #[arg(long)]
        force: bool,
    },
}

pub fn run(ctx: &Ctx, args: AudioArgs) -> anyhow::Result<()> {
    if !ctx.config.audio.enabled {
        bail!("Audio is turned off: set `enabled = true` under [audio] in the config");
    }
    match args.command {
        AudioCommand::Convert { path } => convert(ctx, &path),
        AudioCommand::Models => crate::audio_say::models(ctx),
        AudioCommand::Say(args) => crate::audio_say::say(ctx, *args),
        AudioCommand::Export { book, out, format } => {
            crate::audio_export::export(ctx, &book, &out, format)
        }
        AudioCommand::Status => status(ctx),
        AudioCommand::Release { force } => release(ctx, force),
    }
}

fn convert(ctx: &Ctx, path: &std::path::Path) -> anyhow::Result<()> {
    let models_dir = ctx.config.audio.resolve_models_dir(ctx.paths.install_dir());
    let outcomes = convert::convert_path(path, &models_dir)
        .with_context(|| format!("cannot convert '{}'", path.display()))?;
    if outcomes.is_empty() {
        println!(
            "No .pt, .pth, .bin or .ckpt files found in {}",
            path.display()
        );
        return Ok(());
    }
    let mut failed = 0;
    for outcome in &outcomes {
        match &outcome.result {
            Ok(report) => println!("{}", describe(report)),
            Err(error) => {
                failed += 1;
                eprintln!("FAILED  {error}");
            }
        }
    }
    println!(
        "{} of {} files converted into {}",
        outcomes.len() - failed,
        outcomes.len(),
        models_dir.join(convert::CONVERTED_DIR).display()
    );
    if failed > 0 {
        bail!("{failed} file(s) could not be converted");
    }
    Ok(())
}

fn describe(report: &ConvertReport) -> String {
    let state = if report.already_done {
        "kept   "
    } else {
        "created"
    };
    format!(
        "{state} {} ({} tensors) <- {}",
        report.output.display(),
        report.tensors,
        report.source.display()
    )
}

fn status(ctx: &Ctx) -> anyhow::Result<()> {
    match lease_file::read_lease(&ctx.paths) {
        Some(held) => {
            println!(
                "The GPU is held by Audio (pid {}, model {}).",
                held.pid, held.model
            );
            println!("Chat and API clients are paused. `slimllm audio release` gives it back.");
        }
        None => println!("The GPU is free for Chat (no Audio lease)."),
    }
    match gpu::NvidiaSmi.used_mb() {
        Some(mb) => println!("VRAM in use: {mb} MiB"),
        None => println!("VRAM in use: unknown (nvidia-smi not available)"),
    }
    Ok(())
}

fn release(ctx: &Ctx, force: bool) -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
    let host = gpu::SlimHost {
        config: ctx.config.clone(),
        config_path: ctx.config_path.clone(),
        paths: ctx.paths.clone(),
        exe,
    };
    let runtime = tokio::runtime::Runtime::new().context("cannot start the async runtime")?;
    match runtime.block_on(gpu::release_from_cli(&host, &ctx.paths, force))? {
        gpu::ReleaseOutcome::NotHeld => println!("Audio does not hold the GPU."),
        gpu::ReleaseOutcome::OwnerRunning(held) => bail!(
            "Audio (pid {}, model {}) is still running. Unload the model in its window; \
             if it is stuck, run `slimllm audio release --force`.",
            held.pid,
            held.model
        ),
        gpu::ReleaseOutcome::HeldByOther(held) => {
            bail!("{}", held_by_other_text(&held))
        }
        gpu::ReleaseOutcome::Released {
            lease,
            engine_restarted,
        } => {
            println!("Released the GPU lease of model {}.", lease.model);
            if engine_restarted {
                println!("The chat engine was started again. Reload your chat model in Chat.");
            }
        }
    }
    Ok(())
}

/// What `audio release` says when another tool (not Audio) holds the GPU.
fn held_by_other_text(held: &lease_file::Lease) -> String {
    let mut text = format!(
        "The graphics card is held by {} (pid {}).",
        held.owner_name(),
        held.pid
    );
    if let Some(owner) = lease_file::Owner::from_str(&held.owner) {
        text.push_str(&format!(" Release it with `{}`.", owner.release_command()));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use lease_file::{Lease, Owner};

    #[test]
    fn images_lease_gets_the_images_release_command() {
        let lease = Lease::new(Owner::Images, "flux");
        assert_eq!(
            held_by_other_text(&lease),
            format!(
                "The graphics card is held by Images (pid {}). Release it with `slimllm image release`.",
                lease.pid
            )
        );
    }

    #[test]
    fn unknown_owner_has_no_command() {
        let mut lease = Lease::new(Owner::Images, "x");
        lease.owner = "future".into();
        let text = held_by_other_text(&lease);
        assert!(text.contains("another SlimLLM tool") && !text.contains("Release"));
    }
}
