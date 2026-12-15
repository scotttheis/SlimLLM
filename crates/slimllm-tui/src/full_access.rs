//! The full-access CLI: its instructions (AGENTS.md), working folder (`/cd`), and the
//! model warm-up.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use slimllm_core::chat::{ChatClient, ChatRequest, WireMessage, auto_model};
use slimllm_core::client::ClientSettings;
use slimllm_mcp::computer::ComputerTools;
use slimllm_mcp::toolloop::openai_tools;

use crate::app::Reply;
use crate::mcp_tasks::ReplySender;

const INSTRUCTIONS_FILE: &str = "AGENTS.md";

/// What `slimllm tui --full-access` adds to a chat.
#[derive(Clone, Debug)]
pub struct FullAccess {
    pub tools: ComputerTools,
    /// Sent ahead of every conversation (instructions and AGENTS.md); it is not stored in
    /// saved chats.
    pub system_prompt: String,
    /// Shown on screen at the start and after `/cd`.
    pub notice: String,
    /// The folder the CLI started in; its AGENTS.md always applies.
    home: PathBuf,
    dir: PathBuf,
}

impl FullAccess {
    /// Starts in `dir`.
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        Self::build(dir.to_path_buf(), dir.to_path_buf())
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `/cd`: `folder` is absolute or relative to the current one. The new folder's
    /// AGENTS.md, if any, is added to the starting folder's.
    pub fn change_dir(&self, folder: &str) -> Result<Self, String> {
        let folder = folder.trim().trim_matches('"');
        if folder.is_empty() {
            return Err(format!(
                "You are in {}. To move: /cd <folder>",
                self.dir.display()
            ));
        }
        // "G:" alone means the drive's top folder here, as people expect.
        let folder = if folder.len() == 2 && folder.ends_with(':') {
            format!("{folder}{}", std::path::MAIN_SEPARATOR)
        } else {
            folder.to_owned()
        };
        let mut next = PathBuf::new();
        // Resolves "..", which a plain join would keep in the path.
        for part in self.dir.join(&folder).components() {
            match part {
                std::path::Component::ParentDir => drop(next.pop()),
                std::path::Component::CurDir => {}
                other => next.push(other),
            }
        }
        if !next.is_dir() {
            return Err(format!("There is no folder {}.", next.display()));
        }
        Self::build(self.home.clone(), next)
            .map_err(|error| format!("Cannot read {INSTRUCTIONS_FILE} there: {error}"))
    }

    fn build(home: PathBuf, dir: PathBuf) -> std::io::Result<Self> {
        let os = std::env::consts::OS;
        let mut system_prompt = format!(
            "You are a local AI assistant working directly on the user's computer ({os}). \
             You have full access through the computer__ tools: read, write and edit files, \
             list folders and run commands. They run immediately, without confirmation. Your \
             working folder is {}. Do the work with the tools instead of describing it, and \
             report what happened truthfully.",
            dir.display()
        );
        let mut folders = vec![&home];
        if dir != home {
            folders.push(&dir);
        }
        let mut read = Vec::new();
        for folder in folders {
            let file = folder.join(INSTRUCTIONS_FILE);
            let bytes = match std::fs::read(&file) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let text = String::from_utf8_lossy(&bytes);
            let text = text.trim_start_matches('\u{feff}');
            system_prompt.push_str(&format!(
                "\n\nFollow these instructions from {}:\n\n{text}",
                file.display()
            ));
            read.push(format!(
                "{} ({} KB)",
                file.display(),
                text.len().div_ceil(1024)
            ));
        }
        let read = if read.is_empty() {
            format!("No {INSTRUCTIONS_FILE} found.")
        } else {
            format!("Read {}.", read.join(" and "))
        };
        let notice = format!(
            "FULL ACCESS in {}: the model changes files and runs commands without asking. \
             Esc stops it. {read}",
            dir.display()
        );
        Ok(Self {
            tools: ComputerTools::new(&dir),
            system_prompt,
            notice,
            home,
            dir,
        })
    }

    /// Puts the system prompt first, merged with the chat's own one (some chat templates
    /// accept only one system message).
    pub(crate) fn prepend(&self, messages: &mut Vec<WireMessage>) {
        match messages.first_mut() {
            Some(first) if first.role == "system" => {
                first.content = format!("{}\n\n{}", self.system_prompt, first.content);
            }
            _ => messages.insert(0, WireMessage::new("system", &self.system_prompt)),
        }
    }
}

/// Loads the model and has it read the system prompt before the first message, so the
/// first answer starts quickly.
pub(crate) fn warm_up(
    client: Arc<ChatClient>,
    settings: ClientSettings,
    full: FullAccess,
    tx: ReplySender,
) {
    tokio::spawn(async move {
        let result = async {
            let model = match settings.model.clone() {
                Some(model) => model,
                None => auto_model(&settings).await?,
            };
            let mut messages = vec![WireMessage::new("user", "Reply with OK.")];
            full.prepend(&mut messages);
            let mut params = serde_json::Map::new();
            params.insert("max_tokens".into(), 1.into());
            params.insert("tools".into(), openai_tools(&ComputerTools::tools()));
            let request = ChatRequest {
                model: Some(model.clone()),
                messages,
                params,
            };
            let mut stream = client.stream(&request).await?;
            while let Some(event) = stream.next().await {
                event?;
            }
            Ok::<_, slimllm_core::Error>(model)
        }
        .await;
        let text = match result {
            Ok(model) => format!("Ready: {model} is loaded and has read its instructions."),
            Err(error) => format!("Could not prepare the model: {error}"),
        };
        let _ = tx.send((0, Reply::Notice(text)));
    });
}

#[cfg(test)]
#[path = "full_access_tests.rs"]
mod tests;
