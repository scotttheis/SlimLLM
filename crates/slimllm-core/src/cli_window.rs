//! Opens the full-access terminal chat in a new, visible terminal window: the app's CLI
//! button and the MCP `open_cli` tool.

use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(not(target_os = "macos"))]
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

/// Terminal is asked through AppleScript; macOS has no terminal program to start directly.
#[cfg(target_os = "macos")]
fn terminal(args: &[String]) -> Command {
    let mut command = Command::new("osascript");
    command
        .args(["-e", &apple_script(args)])
        .args(["-e", "tell application \"Terminal\" to activate"])
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}

/// One shell command from `args`, inside an AppleScript string. The new window starts in the
/// home folder; `slimllm tui` gets its starting folder from `--dir`.
#[cfg(any(target_os = "macos", test))]
fn apple_script(args: &[String]) -> String {
    let line: Vec<String> = args
        .iter()
        .map(|a| format!("'{}'", a.replace('\'', r"'\''")))
        .collect();
    let line = line.join(" ").replace('\\', r"\\").replace('"', "\\\"");
    format!("tell application \"Terminal\" to do script \"{line}\"")
}

#[cfg(not(any(windows, target_os = "macos")))]
fn terminal(args: &[String]) -> Command {
    let mut command = Command::new("x-terminal-emulator");
    command.arg("-e").args(args).stdin(Stdio::null());
    hide_std(&mut command);
    command
}

#[cfg(test)]
mod tests {
    #[test]
    fn mac_terminal_command_keeps_spaces_and_quotes_together() {
        let script = super::apple_script(&["/a b/slimllm".into(), "it's".into()]);
        assert_eq!(
            script,
            r#"tell application "Terminal" to do script "'/a b/slimllm' 'it'\\''s'""#
        );
    }
}
