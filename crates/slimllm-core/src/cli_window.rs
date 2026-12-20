//! Opens the full-access terminal chat in a new, visible terminal window: the app's CLI
//! button and the MCP `open_cli` tool.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::engine::process::hide_std;
use crate::{Error, Result};

/// Characters the Windows command interpreter would read as syntax.
const UNSAFE: [char; 7] = ['&', '|', '<', '>', '^', '%', '"'];

/// Starts `slimllm tui --full-access` in `dir`, with `model` when one is given. The window
/// reads `agents` (the `.MD` file) when it is given, and no agents file otherwise.
pub fn open(
    exe: &Path,
    config_path: Option<&Path>,
    dir: &Path,
    model: Option<&str>,
    agents: Option<&Path>,
) -> Result<()> {
    if !dir.is_dir() {
        return Err(Error::Message(format!(
            "the starting folder {} does not exist ([client] work_dir)",
            dir.display()
        )));
    }
    let mut args = vec![exe.display().to_string()];
    if let Some(config) = config_path {
        let config = std::path::absolute(config)
            .map_err(|e| Error::Message(format!("bad config path: {e}")))?;
        args.extend(["--config".into(), config.display().to_string()]);
    }
    args.extend(["tui".into(), "--full-access".into(), "--dir".into()]);
    args.push(dir.display().to_string());
    match agents {
        Some(file) => args.extend(["--agents-file".into(), file.display().to_string()]),
        None => args.push("--no-agents-file".into()),
    }
    if let Some(model) = model {
        args.extend(["--model".into(), model.to_owned()]);
    }
    if let Some(bad) = args.iter().find(|a| a.contains(UNSAFE)) {
        return Err(Error::Message(format!(
            "cannot open the CLI: '{bad}' contains a character the terminal would misread"
        )));
    }
    terminal(&args)
        .current_dir(dir)
        .spawn()
        .map_err(|e| Error::Message(format!("cannot open a terminal window: {e}")))?;
    Ok(())
}

/// `start` gives the program its own console; the helper `cmd` itself stays hidden.
#[cfg(windows)]
fn terminal(args: &[String]) -> Command {
    let mut command = Command::new("cmd.exe");
    command
        .args(["/d", "/c", "start", "SlimLLM CLI"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hide_std(&mut command);
    command
}

#[cfg(not(windows))]
fn terminal(args: &[String]) -> Command {
    let mut command = Command::new("x-terminal-emulator");
    command.arg("-e").args(args).stdin(Stdio::null());
    hide_std(&mut command);
    command
}
