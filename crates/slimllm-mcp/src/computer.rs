//! Full-access tools (`slimllm tui --full-access`, the app's CLI button): the model reads,
//! writes and edits any file and runs any command as the user, without asking. That is the
//! user's decision (the project plan Rule 16 and Section 8, 2026-11-27). The desktop chat's Assistant
//! button gives the same tools while it is lit (user decision 2026-12-19). No other chat, MCP
//! host or remote caller gets them.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use rmcp::model::{JsonObject, Tool};
use serde_json::{Value, json};

const PREFIX: &str = "computer__";
const RUN: &str = "computer__run";
const READ: &str = "computer__read_file";
const WRITE: &str = "computer__write_file";
const EDIT: &str = "computer__edit_file";
const LIST: &str = "computer__list_dir";

/// Longest tool result, in characters, so one call cannot fill the model's context.
const MAX_RESULT: usize = 12_000;
const DEFAULT_TIMEOUT_SECS: u64 = 120;
const MAX_TIMEOUT_SECS: u64 = 3600;

/// What the model is told while the desktop app's Assistant button is lit.
#[must_use]
pub fn assistant_instructions(dir: &Path) -> String {
    format!(
        "You are a local AI assistant working directly on the user's computer ({}). You have \
         full access through the computer__ tools: read, write and edit files, list folders \
         and run commands. They run immediately, without confirmation. Your working folder is \
         {}. Do the work with the tools instead of describing it, and report what happened \
         truthfully. The computer__ tools work with anything on this computer, including \
         opening any program (Notepad, for example). The apps__ tools cover only the few apps \
         they name, so never look there for anything else. If a program has to be open, open it yourself (on Windows, Start-Process \
         with its path) instead of asking the user to. That includes an app tool that answers \
         that its desktop window is unavailable: that window program is usually in the same \
         folder as the app's connector under %LOCALAPPDATA%\\Programs. Then try the tool \
         again.",
        std::env::consts::OS,
        dir.display()
    )
}

/// The tools, with the folder that relative paths and commands start in.
#[derive(Clone, Debug)]
pub struct ComputerTools {
    dir: PathBuf,
}

impl ComputerTools {
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    #[must_use]
    pub fn handles(name: &str) -> bool {
        name.starts_with(PREFIX)
    }

    #[must_use]
    pub fn tools() -> Vec<(String, Tool)> {
        let shell = if cfg!(windows) { "PowerShell" } else { "sh" };
        let platform_hint = if cfg!(target_os = "macos") {
            " For current RAM usage, run `/usr/bin/top -l 1 -n 0` and read the PhysMem line. \
             For total installed RAM, run `/usr/sbin/sysctl -n hw.memsize` (bytes). \
             For memory pressure, run `/usr/bin/memory_pressure` without arguments."
        } else {
            ""
        };
        let path = json!({"type": "string", "description": "Absolute, or relative to the starting folder"});
        let text = json!({"type": "string"});
        let number = json!({"type": "integer", "minimum": 1});
        [
            tool(
                RUN,
                format!(
                    "Run a {shell} command in the starting folder and return its output. This \
                     also opens programs on the user's screen. For a natural language request, \
                     choose and run the appropriate command yourself and answer from its output. \
                     For a system query, use a read-only command that directly reports the \
                     requested value.{platform_hint}"
                ),
                json!({"command": text, "timeout_secs": number}),
                &["command"],
            ),
            tool(
                READ,
                "Read a text file. Long files are cut; continue with start_line. What you read \
                 stays in this conversation: do not read it again unless it has changed."
                    .into(),
                json!({"path": path, "start_line": number}),
                &["path"],
            ),
            tool(
                WRITE,
                "Create or overwrite a file; missing folders are created.".into(),
                json!({"path": path, "content": text}),
                &["path", "content"],
            ),
            tool(
                EDIT,
                "Replace old_text, which must occur exactly once in the file, with new_text."
                    .into(),
                json!({"path": path, "old_text": text, "new_text": text}),
                &["path", "old_text", "new_text"],
            ),
            tool(
                LIST,
                "List a folder.".into(),
                json!({"path": path}),
                &["path"],
            ),
        ]
        .into()
    }

    /// Runs one call and returns what the model receives.
    pub async fn call(&self, name: &str, args: &JsonObject) -> Result<String, String> {
        match name {
            RUN => {
                let secs = args
                    .get("timeout_secs")
                    .and_then(Value::as_u64)
                    .unwrap_or(DEFAULT_TIMEOUT_SECS)
                    .clamp(1, MAX_TIMEOUT_SECS);
                self.run(string(args, "command")?, Duration::from_secs(secs))
                    .await
            }
            READ => {
                let path = self.resolve(string(args, "path")?);
                let start = args.get("start_line").and_then(Value::as_u64).unwrap_or(1);
                read(&path, usize::try_from(start).unwrap_or(usize::MAX)).await
            }
            WRITE => {
                let path = self.resolve(string(args, "path")?);
                let content = string(args, "content")?;
                if let Some(parent) = path.parent() {
                    tokio::fs::create_dir_all(parent)
                        .await
                        .map_err(|e| failed("create the folder of", &path, &e))?;
                }
                tokio::fs::write(&path, content)
                    .await
                    .map_err(|e| failed("write", &path, &e))?;
                Ok(format!(
                    "Wrote {} bytes to {}.",
                    content.len(),
                    path.display()
                ))
            }
            EDIT => {
                let path = self.resolve(string(args, "path")?);
                edit(&path, string(args, "old_text")?, string(args, "new_text")?).await
            }
            LIST => list(&self.resolve(string(args, "path")?)).await,
            _ => Err(format!("there is no tool named '{name}'")),
        }
    }

    fn resolve(&self, path: &str) -> PathBuf {
        self.dir.join(path)
    }

    async fn run(&self, command: &str, limit: Duration) -> Result<String, String> {
        let mut process = shell(command);
        process
            .current_dir(&self.dir)
            .stdin(Stdio::null())
            // Cancelling the answer (Esc) drops the future, which ends the command.
            .kill_on_drop(true);
        let output = tokio::time::timeout(limit, process.output())
            .await
            .map_err(|_| format!("the command ran longer than {} s", limit.as_secs()))?
            .map_err(|e| format!("cannot run the command: {e}"))?;
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        let code = output
            .status
            .code()
            .map_or_else(|| "none".to_owned(), |c| c.to_string());
        Ok(format!("exit code {code}\n{}", cut(&text)))
    }
}

#[cfg(windows)]
fn shell(command: &str) -> tokio::process::Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut process = tokio::process::Command::new("powershell.exe");
    process
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; {command}"
        ))
        .creation_flags(CREATE_NO_WINDOW);
    process
}

#[cfg(not(windows))]
fn shell(command: &str) -> tokio::process::Command {
    let mut process = tokio::process::Command::new("sh");
    process.arg("-c").arg(command);
    process
}

fn tool(name: &str, description: String, properties: Value, required: &[&str]) -> (String, Tool) {
    let mut schema = JsonObject::new();
    schema.insert("type".into(), json!("object"));
    schema.insert("properties".into(), properties);
    schema.insert("required".into(), json!(required));
    (
        name.to_owned(),
        Tool::new(name.to_owned(), description, schema),
    )
}

fn string<'a>(args: &'a JsonObject, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("'{key}' (text) is required"))
}

fn failed(action: &str, path: &Path, error: &std::io::Error) -> String {
    format!("cannot {action} {}: {error}", path.display())
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(MAX_RESULT) {
        Some((end, _)) => format!("{}\n[output cut at {MAX_RESULT} characters]", &text[..end]),
        None => text.to_owned(),
    }
}

async fn read(path: &Path, start: usize) -> Result<String, String> {
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|e| failed("read", path, &e))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut out = String::new();
    let mut used = 0;
    for (index, line) in text.lines().enumerate().skip(start.saturating_sub(1)) {
        let length = line.chars().count() + 1;
        if used + length > MAX_RESULT {
            if out.is_empty() {
                return Ok(cut(line));
            }
            out.push_str(&format!(
                "[cut; continue with start_line = {}]\n",
                index + 1
            ));
            break;
        }
        used += length;
        out.push_str(line);
        out.push('\n');
    }
    Ok(out)
}

async fn edit(path: &Path, old: &str, new: &str) -> Result<String, String> {
    let text = tokio::fs::read_to_string(path)
        .await
        .map_err(|e| failed("read", path, &e))?;
    // Models write "\n"; match files with Windows line endings too.
    let (old, new) = if text.contains("\r\n") && !old.contains("\r\n") {
        (old.replace('\n', "\r\n"), new.replace('\n', "\r\n"))
    } else {
        (old.to_owned(), new.to_owned())
    };
    let count = if old.is_empty() {
        0
    } else {
        text.matches(&old).count()
    };
    if count != 1 {
        return Err(format!(
            "old_text must occur exactly once; it occurs {count} times"
        ));
    }
    tokio::fs::write(path, text.replacen(&old, &new, 1))
        .await
        .map_err(|e| failed("write", path, &e))?;
    Ok(format!("Edited {}.", path.display()))
}

async fn list(path: &Path) -> Result<String, String> {
    let mut entries = tokio::fs::read_dir(path)
        .await
        .map_err(|e| failed("list", path, &e))?;
    let mut names = Vec::new();
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|e| failed("list", path, &e))?
    {
        let folder = entry.file_type().await.is_ok_and(|t| t.is_dir());
        let name = entry.file_name().to_string_lossy().into_owned();
        names.push(if folder { format!("{name}/") } else { name });
    }
    names.sort();
    Ok(cut(&names.join("\n")))
}

#[cfg(test)]
#[path = "computer_tests.rs"]
mod tests;
