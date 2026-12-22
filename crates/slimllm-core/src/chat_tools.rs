//! What the chat screen's `.MD` and Assistant buttons remember (the chosen agents file and
//! the Assistant's name), shared by the desktop app, the terminal and MCP. Saved in
//! `<data_dir>/chat_tools.json`. Whether a button is lit is never saved: every new chat,
//! reopened chat and app restart begins with both off.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "chat_tools.json";
const SWITCH_REQUEST: &str = "chat_switch_request.json";

/// What the full-access button is called until it is renamed.
pub const DEFAULT_ASSISTANT_NAME: &str = "Assistant";
/// Longest name the button takes, so it stays one button.
pub const MAX_NAME_CHARS: usize = 24;
/// Rough characters per token; low, so a file is judged too big rather than too small.
const CHARS_PER_TOKEN: u64 = 3;
/// An agents file may take at most this share of the model's context (percent).
const FILE_SHARE: u64 = 75;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatTools {
    /// The file `.MD` points to.
    pub agents_file: Option<PathBuf>,
    pub assistant_name: Option<String>,
}

impl ChatTools {
    /// The saved choices; defaults when the file is missing or unreadable.
    #[must_use]
    pub fn load(data_dir: &Path) -> Self {
        std::fs::read_to_string(data_dir.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        std::fs::write(data_dir.join(FILE), serde_json::to_string_pretty(self)?)
    }

    #[must_use]
    pub fn assistant_label(&self) -> &str {
        self.assistant_name
            .as_deref()
            .unwrap_or(DEFAULT_ASSISTANT_NAME)
    }

    /// Takes a typed name; blank goes back to the default, long ones are cut.
    pub fn rename_assistant(&mut self, name: &str) {
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .chars()
            .take(MAX_NAME_CHARS)
            .collect();
        let name = name.trim_end();
        self.assistant_name =
            (!name.is_empty() && name != DEFAULT_ASSISTANT_NAME).then(|| name.to_owned());
    }
}

/// The agents file's text, read fresh. The error is a plain sentence for the person.
pub fn read_agents(path: &Path) -> Result<String, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes)
            .trim_start_matches('\u{feff}')
            .to_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(format!(
            "Your agents file is not there any more: {}",
            path.display()
        )),
        Err(error) => Err(format!(
            "Your agents file could not be read ({}): {error}",
            path.display()
        )),
    }
}

/// A warning when `text` cannot fit beside a conversation in a context of `size` tokens.
#[must_use]
pub fn too_big(text: &str, size: u64) -> Option<String> {
    let tokens = (text.chars().count() as u64).div_ceil(CHARS_PER_TOKEN);
    (tokens > size.saturating_mul(FILE_SHARE) / 100).then(|| {
        format!(
            "Your agents file is too big for this model's memory: it is about {tokens} \
             tokens and the model holds {size}."
        )
    })
}

/// How the file's text is put in front of the model.
#[must_use]
pub fn agents_instructions(path: &Path, text: &str) -> String {
    format!(
        "Follow these instructions from {}:\n\n{text}",
        path.display()
    )
}

/// Which buttons someone asked to switch (MCP); `None` leaves that one as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Switch {
    pub md: Option<bool>,
    pub assistant: Option<bool>,
}

/// Asks an open window to switch its buttons.
pub fn request_switch(data_dir: &Path, switch: Switch) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let path = data_dir.join(SWITCH_REQUEST);
    let pending: Switch = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let merged = Switch {
        md: switch.md.or(pending.md),
        assistant: switch.assistant.or(pending.assistant),
    };
    std::fs::write(path, serde_json::to_string(&merged)?)
}

/// The switch asked for since the last call, reported once. The window also calls this when
/// it opens and ignores the answer, so a button never starts lit.
pub fn take_switch_request(data_dir: &Path) -> Option<Switch> {
    let path = data_dir.join(SWITCH_REQUEST);
    let text = std::fs::read_to_string(&path).ok()?;
    std::fs::remove_file(&path).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_back_and_names_are_tidied() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ChatTools::load(dir.path()), ChatTools::default());
        let mut tools = ChatTools {
            agents_file: Some("C:/agents.md".into()),
            assistant_name: None,
        };
        assert_eq!(tools.assistant_label(), "Assistant");
        tools.rename_assistant("  Jarvis\n ");
        tools.save(dir.path()).unwrap();
        assert_eq!(ChatTools::load(dir.path()), tools);
        assert_eq!(tools.assistant_label(), "Jarvis");
        tools.rename_assistant(&"x".repeat(80));
        assert_eq!(tools.assistant_label().len(), MAX_NAME_CHARS);
        tools.rename_assistant("   ");
        assert_eq!(tools.assistant_label(), "Assistant");
    }

    #[test]
    fn missing_and_oversized_files_are_reported_in_plain_words() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("AGENTS.md");
        assert!(
            read_agents(&path)
                .unwrap_err()
                .contains("not there any more")
        );
        std::fs::write(&path, "\u{feff}Say pear.").unwrap();
        assert_eq!(read_agents(&path).unwrap(), "Say pear.");
        assert_eq!(too_big("Say pear.", 1000), None);
        assert!(
            too_big(&"a".repeat(3000), 1000)
                .unwrap()
                .contains("too big")
        );
    }

    #[test]
    fn a_switch_request_is_merged_and_taken_once() {
        let dir = tempfile::tempdir().unwrap();
        let md = Switch {
            md: Some(true),
            assistant: None,
        };
        let assistant = Switch {
            md: None,
            assistant: Some(true),
        };
        request_switch(dir.path(), md).unwrap();
        request_switch(dir.path(), assistant).unwrap();
        let both = take_switch_request(dir.path()).unwrap();
        assert_eq!((both.md, both.assistant), (Some(true), Some(true)));
        assert_eq!(take_switch_request(dir.path()), None);
    }
}
