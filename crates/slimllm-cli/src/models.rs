//! `slimllm models`: with no subcommand, the router's model list when it runs, else the GGUF
//! files on disk. `list`, `scan` and `get` use the model hub, the same list the app shows.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::bail;
use clap::{Args, Subcommand, ValueEnum};
use slimllm_core::download::Progress;
use slimllm_core::engine::ModelEntry;
use slimllm_core::engine::control::list_models;
use slimllm_core::models::{Availability, Entry, Kind, Place};
use slimllm_core::setup::size_words;
use slimllm_mcp::models_hub::{GetError, Hub};

use crate::Ctx;

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct ModelsArgs {
    /// Without a subcommand: print JSON instead of a table.
    #[arg(long)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Option<ModelsCommand>,
}

#[derive(Debug, Subcommand)]
pub enum ModelsCommand {
    /// Every Chat, Audio and Voice model with its status, size and suggestion.
    List {
        /// Only models of this kind.
        #[arg(long, value_enum)]
        kind: Option<KindArg>,
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Look for models already on this computer (LM Studio, the Hugging Face cache, the models
    /// folders). Nothing is copied or moved.
    Scan {
        /// Add this folder to the places searched (it is remembered).
        #[arg(long, value_name = "PATH")]
        folder: Option<PathBuf>,
    },
    /// Download a model that is not here yet. Ctrl+C stops it; `get` again carries on.
    Get {
        /// The id from `slimllm models list`.
        id: String,
    },
}

/// The kinds `list --kind` accepts.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum KindArg {
    Chat,
    Audio,
    Voice,
}

impl KindArg {
    fn kind(self) -> Kind {
        match self {
            Self::Chat => Kind::Chat,
            Self::Audio => Kind::Audio,
            Self::Voice => Kind::Voice,
        }
    }
}

pub async fn models(ctx: &Ctx, args: ModelsArgs) -> anyhow::Result<()> {
    match args.command {
        None => router_list(ctx, args.json).await,
        Some(ModelsCommand::List { kind, json }) => {
            list(ctx, kind.map(KindArg::kind), json);
            Ok(())
        }
        Some(ModelsCommand::Scan { folder }) => scan(ctx, folder),
        Some(ModelsCommand::Get { id }) => get(ctx, &id).await,
    }
}

/// The router's list (when the engine runs), else the files in the models folder.
async fn router_list(ctx: &Ctx, json: bool) -> anyhow::Result<()> {
    let list = list_models(&ctx.paths).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list.models)?);
        return Ok(());
    }
    println!("Models from {}:", list.source);
    if list.models.is_empty() {
        println!(
            "  (none; put .gguf files in {})",
            ctx.paths.models_dir().display()
        );
    }
    print_router_table(&list.models);
    Ok(())
}

fn hub(ctx: &Ctx) -> Hub {
    Hub::new(
        ctx.config.clone(),
        ctx.paths.clone(),
        slimllm_core::config::config_file_path(ctx.config_path.as_deref()),
    )
}

fn list(ctx: &Ctx, kind: Option<Kind>, json: bool) {
    let entries = hub(ctx).list(kind);
    if json {
        match serde_json::to_string_pretty(&entries) {
            Ok(text) => println!("{text}"),
            Err(e) => eprintln!("error: {e}"),
        }
    } else {
        print!("{}", table(&entries));
    }
}

/// `slimllm models scan`: looks in the usual places (and a given folder, which is kept).
fn scan(ctx: &Ctx, folder: Option<PathBuf>) -> anyhow::Result<()> {
    if let Some(folder) = &folder
        && !folder.is_dir()
    {
        bail!("{} is not a folder.", folder.display());
    }
    let counts = hub(ctx).rescan(folder)?;
    println!(
        "Found {} catalog models and {} other chat models in other folders.",
        counts.matched, counts.found_chat
    );
    println!("See them with `slimllm models list`.");
    Ok(())
}

/// `slimllm models get <id>`: downloads the model (checked, resumable). Ctrl+C stops it.
async fn get(ctx: &Ctx, id: &str) -> anyhow::Result<()> {
    let hub = Arc::new(hub(ctx));
    let stopper = Arc::clone(&hub);
    let job = id.to_owned();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            stopper.cancel(&job);
        }
    });
    let printer = Printer::default();
    match hub.get(id, &|p: Progress| printer.show(&p)).await {
        Ok(true) => {
            println!("{id} is downloaded and checked.");
            println!(
                "If SlimLLM is running, run `slimllm stop` then `slimllm start` so the engine sees it; then load it."
            );
            Ok(())
        }
        Ok(false) => {
            println!("{id} is ready.");
            Ok(())
        }
        Err(GetError::Cancelled) => {
            println!("Stopped. Run `slimllm models get {id}` again to carry on where it stopped.");
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

/// Prints a progress line when the file changes or every 5 percent, not on every chunk.
#[derive(Default)]
struct Printer {
    last: Mutex<Option<(String, u64)>>,
}

impl Printer {
    fn show(&self, p: &Progress) {
        let percent = percent(p.bytes_done, p.bytes_total);
        let bucket = percent / 5;
        let Ok(mut last) = self.last.lock() else {
            return;
        };
        if last.as_ref() == Some(&(p.file.clone(), bucket)) {
            return;
        }
        *last = Some((p.file.clone(), bucket));
        eprintln!(
            "  Downloading {percent} % ({} of {}) {}",
            size_words(p.bytes_done),
            size_words(p.bytes_total),
            p.file
        );
    }
}

/// Whole percent, 0 when the total is unknown.
fn percent(done: u64, total: u64) -> u64 {
    done.saturating_mul(100).checked_div(total).unwrap_or(0)
}

fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Chat => "chat",
        Kind::Audio => "audio",
        Kind::Voice => "voice",
        Kind::Image => "image",
    }
}

/// The status in plain words.
fn status_words(entry: &Entry) -> String {
    match &entry.availability {
        Availability::Ready => match &entry.place {
            Some(Place {
                found_in: Some(from),
                ..
            }) => format!("ready, from {from}"),
            _ => "ready".to_owned(),
        },
        Availability::Download { .. } => "not here yet".to_owned(),
        Availability::NeedsSignIn => "needs Hugging Face sign-in".to_owned(),
        Availability::NeedsTerms { .. } => "needs its terms accepted on its page".to_owned(),
        Availability::Downloading { done, total } => {
            format!("downloading {}%", percent(*done, *total))
        }
        Availability::Unavailable(why) => format!("unavailable: {why}"),
    }
}

/// The table of `slimllm models list`: name, id, kind, size, status, suggestion.
pub(crate) fn table(entries: &[Entry]) -> String {
    if entries.is_empty() {
        return "No models.\n".to_owned();
    }
    let name_width = entries
        .iter()
        .map(|e| e.name.chars().count())
        .max()
        .unwrap_or(0);
    let id_width = entries
        .iter()
        .map(|e| e.id.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for entry in entries {
        let bytes = entry.bytes_total();
        let size = if bytes == 0 {
            "-".to_owned()
        } else {
            size_words(bytes)
        };
        let suggested = if entry.suggested { "  suggested" } else { "" };
        let _ = writeln!(
            out,
            "  {:<name_width$}  {:<id_width$}  {:<5}  {:>8}  {}{suggested}",
            entry.name,
            entry.id,
            kind_word(entry.kind),
            size,
            status_words(entry),
        );
    }
    out
}

/// The router's table (`slimllm models` without a subcommand).
fn print_router_table(entries: &[ModelEntry]) {
    let width = entries.iter().map(|e| e.id.len()).max().unwrap_or(0);
    for entry in entries {
        let size = entry.size_bytes.map_or_else(
            || "-".to_owned(),
            |bytes| format!("{:.1} GiB", bytes as f64 / 1_073_741_824.0),
        );
        let status = entry.status.as_deref().unwrap_or("");
        println!("  {:<width$}  {:>9}  {status}", entry.id, size);
    }
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
