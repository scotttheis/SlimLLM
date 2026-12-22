//! `slimllm token create/list/revoke`: API keys in llama-server's key file.

use clap::Subcommand;
use slimllm_core::keys::{create_key, list_keys, revoke_key, today};

use crate::Ctx;

#[derive(Debug, Subcommand)]
pub enum TokenCommand {
    /// Create a key and print it once.
    Create {
        /// A name for the key, such as the computer or program that uses it.
        #[arg(long)]
        name: String,
    },
    /// Show key names and dates (never the keys).
    List,
    /// Delete the key with this name.
    Revoke { name: String },
}

const RESTART_NOTE: &str =
    "If SlimLLM is running, run `slimllm stop` then `slimllm start` to apply this change.";

pub fn token(ctx: &Ctx, command: TokenCommand) -> anyhow::Result<()> {
    let path = ctx.paths.api_key_file();
    match command {
        TokenCommand::Create { name } => {
            let key = create_key(&path, &name, &today())?;
            println!("Created key '{name}'. It is shown only this once; copy it now:");
            if let Some(tools) = ctx.config.mcp_server.grants.get(&name)
                && !tools.is_empty()
            {
                eprintln!(
                    "Warning: this key inherits the configured remote tool grant for '{name}': {}",
                    tools.join(", ")
                );
            }
            println!();
            println!("  {key}");
            println!();
            println!("Clients send it as the header `Authorization: Bearer <key>`.");
            println!("{RESTART_NOTE}");
        }
        TokenCommand::List => {
            let listing = list_keys(&path)?;
            if listing.named.is_empty() && listing.unnamed == 0 {
                println!("No keys. Create one with `slimllm token create --name <name>`.");
            }
            let width = listing
                .named
                .iter()
                .map(|k| k.name.len())
                .max()
                .unwrap_or(0);
            for key in &listing.named {
                println!("  {:<width$}  created {}", key.name, key.date);
            }
            if listing.unnamed > 0 {
                println!(
                    "  plus {} key(s) without a name (added by hand)",
                    listing.unnamed
                );
            }
            println!("Key file: {}", path.display());
        }
        TokenCommand::Revoke { name } => {
            revoke_key(&path, &name)?;
            println!("Revoked key '{name}'.");
            println!("{RESTART_NOTE}");
        }
    }
    Ok(())
}
