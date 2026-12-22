//! Exporting the open chat as a text file: as a story (indented paragraphs, like a book) or
//! with each turn labelled ("AI:" / the user's name). The user picks their own name.

use std::path::{Path, PathBuf};

use slimllm_core::chats::{Chat, ChatMessage};

use crate::state::{ChatLine, GuiState, Role};

pub const DEFAULT_USER_NAME: &str = "User";
const AI_LABEL: &str = "AI";
const INDENT: &str = "    ";
const PREFS_FILE: &str = "export_settings.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportStyle {
    /// Every paragraph indented, turns separated by a blank line.
    #[default]
    Story,
    /// `AI: text` and `Name: text`.
    Labeled,
}

/// The export box at the bottom of the chats panel.
#[derive(Debug)]
pub struct ExportState {
    pub open: bool,
    pub style: ExportStyle,
    /// What the user is called in the file.
    pub user_name: String,
    /// Folder the files go to (the user's Downloads folder).
    pub dir: Option<PathBuf>,
    /// Folder holding the settings file (SlimLLM's data folder).
    pub prefs_dir: Option<PathBuf>,
    /// Result of the last export, or why it failed.
    pub message: Option<String>,
}

impl Default for ExportState {
    fn default() -> Self {
        Self {
            open: false,
            style: ExportStyle::default(),
            user_name: DEFAULT_USER_NAME.into(),
            dir: None,
            prefs_dir: None,
            message: None,
        }
    }
}

/// The chat as text. Only the user's and the AI's words are exported (no notes, no tool
/// calls). With `Labeled`, the speaker's name starts each turn.
pub fn render(lines: &[ChatLine], style: ExportStyle, user_name: &str) -> String {
    let user_name = match user_name.trim() {
        "" => DEFAULT_USER_NAME,
        name => name,
    };
    let turns: Vec<String> = lines
        .iter()
        .filter(|l| matches!(l.role, Role::User | Role::Assistant) && !l.text.trim().is_empty())
        .map(|l| {
            let text = l.text.trim();
            match style {
                ExportStyle::Story => text
                    .split("\n\n")
                    .map(|p| format!("{INDENT}{}", p.trim().replace('\n', " ")))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                ExportStyle::Labeled => {
                    let who = if l.role == Role::User {
                        user_name
                    } else {
                        AI_LABEL
                    };
                    format!("{who}: {text}")
                }
            }
        })
        .collect();
    let mut out = turns.join("\n\n");
    out.push('\n');
    out
}

/// A file name made from the chat title.
fn file_stem(title: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = clean.trim().chars().take(50).collect::<String>();
    if clean.trim().is_empty() {
        "chat".into()
    } else {
        clean.trim().replace(' ', "_")
    }
}

/// `<dir>/<stem>.<ext>`, or `<stem> (2).<ext>` and so on: an export never overwrites a file.
fn unused_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}).{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

impl GuiState {
    /// The open chat in the chosen style.
    pub fn export_text(&self) -> String {
        render(&self.lines, self.export.style, &self.export.user_name)
    }

    /// Why there is nothing to export, or `None`.
    pub fn export_blocked(&self) -> Option<&'static str> {
        let any = self
            .lines
            .iter()
            .any(|l| matches!(l.role, Role::User | Role::Assistant) && !l.text.trim().is_empty());
        (!any).then_some("There is nothing to export yet.")
    }

    /// Writes the chat to `<exports folder>/<title>.txt`; the message tells where.
    pub fn export_to_file(&mut self) {
        self.export.message = Some(match self.write_export() {
            Ok(path) => format!("Saved to {}", path.display()),
            Err(error) => format!("Could not save: {error}"),
        });
    }

    /// Writes the whole chat as a `.json` file (the saved-chat format) that Import reads
    /// back, next to the text exports.
    pub fn export_json_to_file(&mut self) {
        self.export.message = Some(match self.write_json_export() {
            Ok(path) => format!("Saved to {}", path.display()),
            Err(error) => format!("Could not save: {error}"),
        });
    }

    fn write_json_export(&mut self) -> Result<PathBuf, String> {
        if let Some(reason) = self.export_blocked() {
            return Err(reason.into());
        }
        let dir = self.export.dir.clone().ok_or("no exports folder")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut chat = self.chat.clone();
        chat.messages = self.current_messages();
        chat.model.clone_from(&self.settings.model);
        let text = serde_json::to_string_pretty(&chat).map_err(|e| e.to_string())?;
        let path = unused_path(&dir, &file_stem(&chat.title), "json");
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        Ok(path)
    }

    fn write_export(&self) -> Result<PathBuf, String> {
        if let Some(reason) = self.export_blocked() {
            return Err(reason.into());
        }
        let dir = self.export.dir.clone().ok_or("no exports folder")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let suffix = match self.export.style {
            ExportStyle::Story => "story",
            ExportStyle::Labeled => "labeled",
        };
        let path = unused_path(
            &dir,
            &format!("{}-{suffix}", file_stem(&self.chat.title)),
            "txt",
        );
        std::fs::write(&path, self.export_text()).map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// Reads the saved user name and style (next to the chats folder).
    pub fn load_export_prefs(&mut self, data_dir: &Path) {
        self.export.dir = directories::UserDirs::new()
            .and_then(|dirs| dirs.download_dir().map(Path::to_path_buf))
            .or_else(|| Some(data_dir.join("exports")));
        self.export.prefs_dir = Some(data_dir.to_path_buf());
        let Ok(text) = std::fs::read_to_string(data_dir.join(PREFS_FILE)) else {
            return;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        if let Some(name) = json["user_name"].as_str().filter(|n| !n.trim().is_empty()) {
            self.export.user_name = name.to_owned();
        }
        if json["style"].as_str() == Some("labeled") {
            self.export.style = ExportStyle::Labeled;
        }
    }

    pub fn save_export_prefs(&self) {
        let Some(dir) = self.export.prefs_dir.as_ref() else {
            return;
        };
        let style = match self.export.style {
            ExportStyle::Story => "story",
            ExportStyle::Labeled => "labeled",
        };
        let json = serde_json::json!({"user_name": self.export.user_name, "style": style});
        let _ = std::fs::write(dir.join(PREFS_FILE), json.to_string());
    }
}

/// Splits a label like `Sam: ` off the start of a block: `(label, rest)`.
fn split_label(block: &str) -> Option<(&str, &str)> {
    let (label, rest) = block.split_once(": ")?;
    let ok = !label.is_empty()
        && label.chars().count() <= 40
        && !label.contains('\n')
        && !label.starts_with(char::is_whitespace);
    ok.then_some((label, rest))
}

/// Reads a text export back into a chat. Labeled files (`AI:` / `Name:`) are split by
/// their labels (`AI` is the assistant, any other name is the user); a story file has no
/// labels, so its blocks are taken as alternating turns starting with the user. `title`
/// names the chat.
pub fn chat_from_text(text: &str, title: &str) -> Option<Chat> {
    let blocks: Vec<&str> = text
        .split("\n\n")
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .collect();
    let labeled = blocks.first().is_some_and(|b| split_label(b).is_some())
        && blocks
            .iter()
            .any(|b| split_label(b).is_some_and(|(l, _)| l.eq_ignore_ascii_case(AI_LABEL)));
    let mut turns: Vec<(&str, String)> = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        if labeled {
            if let Some((label, rest)) = split_label(block) {
                let role = if label.eq_ignore_ascii_case(AI_LABEL) {
                    "assistant"
                } else {
                    "user"
                };
                turns.push((role, rest.trim().to_owned()));
            } else if let Some((_, body)) = turns.last_mut() {
                body.push_str("\n\n");
                body.push_str(block);
            }
        } else {
            let role = if i % 2 == 0 { "user" } else { "assistant" };
            turns.push((role, block.replace('\n', " ")));
        }
    }
    if turns.is_empty() {
        return None;
    }
    let mut chat = Chat::new();
    chat.title = title.trim().to_owned();
    if chat.title.is_empty() {
        chat.title = "Imported chat".into();
    }
    chat.messages = turns
        .into_iter()
        .map(|(role, body)| ChatMessage::new(role, body))
        .collect();
    Some(chat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines() -> Vec<ChatLine> {
        vec![
            ChatLine::new(Role::Info, "note"),
            ChatLine::new(Role::User, "Hello there"),
            ChatLine::new(Role::Assistant, "Hi.\n\nHow are you?"),
        ]
    }

    #[test]
    fn story_indents_every_paragraph() {
        let text = render(&lines(), ExportStyle::Story, "Sam");
        assert_eq!(text, "    Hello there\n\n    Hi.\n\n    How are you?\n");
    }

    #[test]
    fn labeled_uses_the_chosen_name() {
        let text = render(&lines(), ExportStyle::Labeled, "Sam");
        assert_eq!(text, "Sam: Hello there\n\nAI: Hi.\n\nHow are you?\n");
        assert!(render(&lines(), ExportStyle::Labeled, " ").starts_with("User: "));
    }

    #[test]
    fn labeled_text_is_read_back() {
        let chat = chat_from_text(
            "Sam: Hello there

AI: Hi.

How are you?
",
            "t",
        )
        .unwrap();
        let got: Vec<(&str, &str)> = chat
            .messages
            .iter()
            .map(|m| (m.role.as_str(), m.content.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("user", "Hello there"),
                (
                    "assistant",
                    "Hi.

How are you?"
                )
            ]
        );
    }

    #[test]
    fn story_text_alternates_turns() {
        let chat = chat_from_text(
            "    One

    Two

    Three
",
            "",
        )
        .unwrap();
        let roles: Vec<&str> = chat.messages.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        assert_eq!(chat.messages[0].content, "One");
        assert_eq!(chat.title, "Imported chat");
        assert!(
            chat_from_text(
                "  
", "x"
            )
            .is_none()
        );
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_stem("a/b: c?"), "a_b__c_");
        assert_eq!(file_stem("  "), "chat");
    }
}
