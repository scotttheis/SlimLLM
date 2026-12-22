//! `slimllm hf status|connect|disconnect`: the one Hugging Face token that gated models use.
//! The token is typed at a prompt, never given as an argument, and never printed.

use std::io::{BufRead as _, Write as _};
use std::path::Path;

use anyhow::Context as _;
use clap::Subcommand;
use slimllm_core::hf::{self, HfError};

use crate::Ctx;

const TOKEN_PAGE: &str = "https://huggingface.co/settings/tokens/new?tokenType=read";

#[derive(Debug, Subcommand)]
pub enum HfCommand {
    /// Whether a token is saved, and whose it is.
    Status,
    /// Check a Read token with Hugging Face and save it if it is accepted.
    Connect,
    /// Delete the saved token.
    Disconnect,
}

pub async fn hf(ctx: &Ctx, command: HfCommand) -> anyhow::Result<()> {
    let data = ctx.paths.data_dir();
    match command {
        HfCommand::Status => status(data).await,
        HfCommand::Connect => connect(data).await,
        HfCommand::Disconnect => disconnect(data),
    }
}

async fn status(data: &Path) -> anyhow::Result<()> {
    let Some(token) = hf::load(data) else {
        println!("Not connected to Hugging Face.");
        return Ok(());
    };
    let client = slimllm_core::setup::download_client()?;
    match hf::whoami(&client, &token).await {
        Ok(name) => println!("Connected to Hugging Face as {name}."),
        Err(HfError::Refused) => println!(
            "A token is saved but Hugging Face no longer accepts it; run `slimllm hf disconnect`, then `slimllm hf connect`."
        ),
        Err(e) => println!("A token is saved; Hugging Face could not confirm it now ({e})."),
    }
    Ok(())
}

async fn connect(data: &Path) -> anyhow::Result<()> {
    println!("Make a Read token on this page: {TOKEN_PAGE}");
    println!("Paste it below and press Enter. WARNING: the text will be visible on screen.");
    print!("Token: ");
    std::io::stdout()
        .flush()
        .context("cannot write to standard output")?;
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .context("cannot read the token from standard input")?;
    let client = slimllm_core::setup::download_client()?;
    match hf::connect(data, &client, &line).await {
        Ok(name) => {
            println!("Connected as {name}. The token is saved; it is never shown again.");
            Ok(())
        }
        Err(e) => Err(anyhow::Error::new(e)),
    }
}

fn disconnect(data: &Path) -> anyhow::Result<()> {
    if hf::forget(data)? {
        println!("Disconnected. The saved token is deleted.");
    } else {
        println!("No token was saved.");
    }
    Ok(())
}

#[cfg(test)]
#[path = "hf_cmd_tests.rs"]
mod tests;
