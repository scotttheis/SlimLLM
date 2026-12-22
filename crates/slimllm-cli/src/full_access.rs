//! `slimllm tui --full-access`: the terminal chat in which the model can read, change and
//! delete files and run commands without asking, after reading the folder's AGENTS.md.

use std::path::PathBuf;

use anyhow::{Context as _, bail};
use slimllm_core::config::Config;
use slimllm_tui::{FullAccess, Instructions};

use crate::Ctx;

/// Tool rounds per message when `[client] max_tool_rounds` is unset: real work takes many.
pub const TOOL_ROUNDS: usize = 100;

#[derive(Debug, clap::Args)]
pub struct FullAccessArgs {
    /// Let the model read, change and delete any file and run any command, WITHOUT asking.
    /// It reads AGENTS.md from the starting folder first.
    #[arg(long)]
    pub full_access: bool,
    /// With --full-access: read this file instead of the folders' AGENTS.md.
    #[arg(long, value_name = "PATH", requires = "full_access")]
    pub agents_file: Option<PathBuf>,
    /// With --full-access: read no agents file at all.
    #[arg(long, requires = "full_access", conflicts_with = "agents_file")]
    pub no_agents_file: bool,
    /// With --full-access: the starting folder (default: [client] work_dir, else home).
    #[arg(long, requires = "full_access")]
    pub dir: Option<PathBuf>,
    /// Model id (default: [client] model, then the loaded model, then the first listed).
    #[arg(long)]
    pub model: Option<String>,
}

/// `None` without `--full-access`. With it, also starts this computer's engine if needed.
/// A failure waits for Enter, so a window opened by the CLI button does not just vanish.
pub async fn prepare(
    ctx: &Ctx,
    args: &FullAccessArgs,
    local: bool,
) -> anyhow::Result<Option<FullAccess>> {
    if !args.full_access {
        return Ok(None);
    }
    let result = async {
        let dir = args
            .dir
            .clone()
            .unwrap_or_else(|| ctx.config.client.work_dir());
        let dir = std::path::absolute(&dir).context("bad starting folder")?;
        if !dir.is_dir() {
            bail!("the starting folder {} does not exist", dir.display());
        }
        if local {
            println!("Starting the engine...");
            crate::control::start(ctx).await?;
        }
        let instructions = match &args.agents_file {
            Some(file) => Instructions::File(std::path::absolute(file).context("bad agents file")?),
            None if args.no_agents_file => Instructions::None,
            None => Instructions::Folders,
        };
        let mut full =
            FullAccess::open_with(&dir, instructions).context("cannot read AGENTS.md")?;
        full.notice.push_str(" Loading the model...");
        Ok::<_, anyhow::Error>(full)
    }
    .await;
    if let Err(error) = &result {
        eprintln!("error: {error:#}\nPress Enter to close.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    result.map(Some)
}

/// What the GUI's CLI button runs: the full-access terminal chat in a new window (the
/// same as the MCP `open_cli` tool).
pub fn open_cli_hook(config_path: Option<PathBuf>) -> slimllm_gui::OpenCliHook {
    std::sync::Arc::new(move |model, agents| {
        let run = || -> anyhow::Result<String> {
            let config = Config::load(config_path.as_deref()).context("cannot load the config")?;
            let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
            let dir = config.client.work_dir();
            slimllm_core::cli_window::open(
                &exe,
                config_path.as_deref(),
                &dir,
                model.as_deref(),
                agents.as_deref(),
            )?;
            Ok(format!("CLI opened in {}.", dir.display()))
        };
        run().map_err(|error| format!("{error:#}"))
    })
}
