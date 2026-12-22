//! `slimllm image ...`: make, edit and manage pictures with the same operations the Images
//! tools use (the image design notes `## MCP`, CLI paragraph).

#[path = "image_cmd_print.rs"]
pub(crate) mod print;
#[path = "image_cmd_wait.rs"]
pub(crate) mod wait;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, bail};
use clap::{Args, Subcommand};
use slimllm_core::engine::handoff::{self, ReleaseOutcome, SlimHost};
use slimllm_core::engine::lease::{self, LeaseCheck, Owner};
use slimllm_core::secret::SecretFiles;
use slimllm_image::ops_types::SendRequest;
use slimllm_image::store::Store;
use slimllm_image::store_types::TurnStatus;
use slimllm_image::{ImageError, Images, Size};

use crate::Ctx;
use print::{list_text, show_text, status_text};

/// Most pictures one edit may take from files.
const MAX_PICTURES: usize = 3;

#[derive(Debug, Args)]
pub struct ImageArgs {
    #[command(subcommand)]
    pub command: ImageCommand,
}

#[derive(Debug, Subcommand)]
pub enum ImageCommand {
    /// Make a new picture from a text description. Waits and prints the progress.
    Create {
        /// What the picture should show.
        prompt: String,
        /// Width and height in pixels, as WIDTHxHEIGHT (otherwise SlimLLM chooses).
        #[arg(long, value_parser = parse_size)]
        size: Option<Size>,
    },
    /// Change a saved picture, or make one from picture files. Waits and prints the progress.
    Edit {
        /// What to change, or what to add.
        prompt: String,
        /// Conversation to edit (ID from `list`).
        #[arg(long)]
        conversation: Option<String>,
        /// Turn to edit (default: the latest result).
        #[arg(long)]
        turn: Option<String>,
        /// A picture file to start from; give up to 3 by repeating the option.
        #[arg(long = "picture", value_name = "PATH")]
        pictures: Vec<PathBuf>,
    },
    /// Make a turn again with the same words and a new random seed. Deletes the old picture
    /// first. Waits and prints progress.
    Retry {
        /// Conversation ID from `list`.
        conversation: String,
        /// Turn to make again.
        turn: String,
    },
    /// Show what the picture maker is doing and what is installed.
    Status,
    /// List saved picture conversations, newest first.
    List,
    /// Show one conversation and its turns.
    Show {
        /// Conversation ID from `list`.
        conversation: String,
    },
    /// Save a copy of a finished picture to a file (.png, .jpg or .webp).
    Export {
        /// Conversation ID from `list`.
        conversation: String,
        /// Where to write the picture file.
        path: PathBuf,
        /// Turn to export (default: the latest finished one).
        #[arg(long)]
        turn: Option<String>,
        /// Replace the file when it already exists.
        #[arg(long)]
        overwrite: bool,
    },
    /// Give a conversation a new title.
    Rename {
        /// Conversation ID from `list`.
        conversation: String,
        /// The new title.
        title: String,
    },
    /// Delete a conversation for good, after copying its pictures to the Output folder.
    /// Needs --yes.
    Delete {
        /// Conversation ID from `list`.
        conversation: String,
        /// Confirm the deletion.
        #[arg(long)]
        yes: bool,
    },
    /// Give the graphics card back to Chat. --force also clears another program's hold.
    Release {
        #[arg(long)]
        force: bool,
    },
}

/// `--size 1024x1024`: width and height, separated by `x`.
fn parse_size(text: &str) -> Result<Size, String> {
    let (w, h) = text
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("'{text}' is not a size: write it as WIDTHxHEIGHT"))?;
    let number = |part: &str| {
        part.trim()
            .parse::<u32>()
            .map_err(|_| format!("'{text}' is not a size: write it as WIDTHxHEIGHT"))
    };
    Ok(Size {
        width: number(w)?,
        height: number(h)?,
    })
}

fn check_pictures(count: usize) -> anyhow::Result<()> {
    if count > MAX_PICTURES {
        bail!("Give at most {MAX_PICTURES} pictures.");
    }
    Ok(())
}

fn check_delete(yes: bool) -> anyhow::Result<()> {
    if !yes {
        bail!("Add --yes to delete this conversation for good.");
    }
    Ok(())
}

/// Entry point for `slimllm image ...`; runs inside the CLI's async runtime.
pub async fn run(ctx: &Ctx, args: ImageArgs) -> anyhow::Result<()> {
    if !ctx.config.images.enabled {
        bail!("Images is turned off: set `enabled = true` under [images] in the config");
    }
    match &args.command {
        ImageCommand::Edit { pictures, .. } => check_pictures(pictures.len())?,
        ImageCommand::Delete { yes, .. } => check_delete(*yes)?,
        _ => {}
    }
    let images = start(ctx)?;
    let result = dispatch(ctx, &images, args.command).await;
    images.shutdown().await;
    result
}

/// The same `Images` the MCP server builds; engine idle release is immediate.
fn start(ctx: &Ctx) -> anyhow::Result<Images> {
    let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
    let deps = Images::real_deps(
        ctx.paths.clone(),
        ctx.config.clone(),
        ctx.config_path.clone(),
        Duration::ZERO,
        exe,
    )?;
    Ok(Images::spawn(&tokio::runtime::Handle::current(), deps))
}

async fn dispatch(ctx: &Ctx, images: &Images, command: ImageCommand) -> anyhow::Result<()> {
    match command {
        ImageCommand::Create { prompt, size } => {
            let request = SendRequest {
                conversation: None,
                prompt,
                attach: Vec::new(),
                base: None,
                size,
                fresh: false,
            };
            let started = images.send(request).await?;
            finish(images, &started).await
        }
        ImageCommand::Edit {
            prompt,
            conversation,
            turn,
            pictures,
        } => {
            let request = SendRequest {
                conversation,
                prompt,
                attach: pictures,
                base: turn,
                size: None,
                fresh: false,
            };
            let started = images.send(request).await?;
            finish(images, &started).await
        }
        ImageCommand::Retry { conversation, turn } => {
            let started = images.retry(&conversation, &turn).await?;
            finish(images, &started).await
        }
        ImageCommand::Status => {
            print!("{}", status_text(images));
            Ok(())
        }
        ImageCommand::List => {
            print!("{}", list_text(images.store()));
            Ok(())
        }
        ImageCommand::Show { conversation } => {
            let found = images.open(&conversation)?;
            print!("{}", show_text(images.store(), &found));
            Ok(())
        }
        ImageCommand::Export {
            conversation,
            path,
            turn,
            overwrite,
        } => export(
            ctx,
            images.store(),
            &conversation,
            &path,
            turn.as_deref(),
            overwrite,
        ),
        ImageCommand::Rename {
            conversation,
            title,
        } => {
            images.store().rename(&conversation, &title)?;
            println!("Renamed conversation {conversation}.");
            Ok(())
        }
        ImageCommand::Delete { conversation, .. } => {
            delete(images, &conversation)?;
            println!("Deleted conversation {conversation}.");
            Ok(())
        }
        ImageCommand::Release { force } => release(ctx, images, force).await,
    }
}

/// Deletes only once the pictures are confirmed in the Output folder.
fn delete(images: &Images, conversation: &str) -> anyhow::Result<()> {
    match images.delete_kept(conversation) {
        Err(ImageError::NoOutput) => bail!(
            "Pick an Output folder first (the Folder button on the Images screen), \
             so your pictures are kept."
        ),
        other => Ok(other?),
    }
}

/// Waits for the turn to end, then prints the picture's file path (or the reason it failed).
async fn finish(
    images: &Images,
    started: &slimllm_image::ops_types::Started,
) -> anyhow::Result<()> {
    let end = wait::follow(images, started).await?;
    let conversation = images.open(&started.conversation)?;
    let turn = conversation.turns.iter().find(|t| t.id == started.turn);
    match (end, turn) {
        (TurnStatus::Done, Some(turn)) => {
            let Some(result) = &turn.result else {
                bail!("The picture is missing.");
            };
            let path = images
                .store()
                .picture_path(&conversation.id, &result.file)?;
            println!("{}", path.display());
            Ok(())
        }
        (TurnStatus::Stopped, _) => bail!("Stopped."),
        (_, Some(turn)) => bail!(
            "{}",
            turn.error
                .as_deref()
                .unwrap_or("The picture could not be made.")
        ),
        (_, None) => bail!("The picture could not be found in its conversation."),
    }
}

fn export(
    ctx: &Ctx,
    store: &Store,
    conversation: &str,
    path: &Path,
    turn: Option<&str>,
    overwrite: bool,
) -> anyhow::Result<()> {
    let secrets = SecretFiles::new(ctx.paths.data_dir(), ctx.config_path.as_deref());
    secrets.refuse(path).map_err(anyhow::Error::msg)?;
    let bytes = store.export(conversation, turn, path, overwrite)?;
    println!("Saved {} ({bytes} bytes).", path.display());
    Ok(())
}

async fn release(ctx: &Ctx, images: &Images, force: bool) -> anyhow::Result<()> {
    let own = matches!(
        lease::check_lease(&ctx.paths),
        LeaseCheck::Held(held)
            if held.pid == std::process::id() && Owner::from_str(&held.owner) == Some(Owner::Images)
    );
    if own {
        images.release().await?;
        println!("Released the GPU lease.");
        return Ok(());
    }
    let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
    let host = SlimHost {
        config: ctx.config.clone(),
        config_path: ctx.config_path.clone(),
        paths: ctx.paths.clone(),
        exe,
    };
    match handoff::release(&host, &ctx.paths, Owner::Images, force).await? {
        ReleaseOutcome::NotHeld => println!("Images does not hold the GPU."),
        ReleaseOutcome::OwnerRunning(held) => bail!(
            "Images (pid {}, model {}) is still running. Stop it in its window; \
             if it is stuck, run `slimllm image release --force`.",
            held.pid,
            held.model
        ),
        ReleaseOutcome::HeldByOther(held) => {
            let command = Owner::from_str(&held.owner)
                .map_or("the other tool's release command", Owner::release_command);
            bail!(
                "The graphics card is held by {} (pid {}). Release it with `{command}`.",
                held.owner_name(),
                held.pid
            )
        }
        ReleaseOutcome::Released {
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

/// `slimllm image` parsing and the store-level checks, without an engine.
#[cfg(test)]
#[path = "image_cmd_tests.rs"]
mod tests;
