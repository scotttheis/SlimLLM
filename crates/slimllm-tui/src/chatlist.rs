//! Saved chats in the TUI (task 5.5): the chat list screen (Ctrl-L) to start a new chat,
//! resume, rename or delete one, and turning the screen's lines into a `Chat` to save.

use crossterm::event::KeyCode;
use slimllm_core::chats::{Chat, ChatList, ChatMessage, NEW_CHAT_TITLE};

use crate::app::{Action, App, Role};
use crate::keys::{self, Command, Context};
use crate::tools_ui::lines_from_messages;

/// Longest automatic title, taken from the first question.
const TITLE_CHARS: usize = 40;

/// Work only the event loop can do, because it owns the chat store.
#[derive(Debug, PartialEq, Eq)]
pub enum ChatsAction {
    List,
    Open(String),
    Delete(String),
    Rename { id: String, title: String },
}

#[derive(Debug, Default)]
pub struct ChatListScreen {
    /// `None` until the store answered.
    pub list: Option<ChatList>,
    /// Row 0 is "New chat"; row `n` is `list.chats[n - 1]`.
    pub selected: usize,
    pub mode: ListMode,
    pub error: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum ListMode {
    #[default]
    Browse,
    /// Editing the selected chat's title.
    Rename(String),
    /// Waiting for `y` to delete the selected chat.
    ConfirmDelete,
}

impl ChatListScreen {
    fn rows(&self) -> usize {
        1 + self.list.as_ref().map_or(0, |list| list.chats.len())
    }

    /// The selected saved chat's id and title (`None` on the "New chat" row).
    pub fn selected_chat(&self) -> Option<(&str, &str)> {
        let chat = self
            .list
            .as_ref()?
            .chats
            .get(self.selected.checked_sub(1)?)?;
        Some((&chat.id, &chat.title))
    }
}

impl App {
    pub(crate) fn chat_list_key(&mut self, code: KeyCode, ctrl: bool) -> Action {
        let Some(screen) = self.chat_list.as_mut() else {
            return Action::None;
        };
        let context = match screen.mode {
            ListMode::Browse => Context::Chats,
            ListMode::Rename(_) => Context::Form,
            ListMode::ConfirmDelete => Context::Confirm,
        };
        let command = keys::command(context, code, ctrl);
        if command == Some(Command::StopOrQuit) {
            return self.stop_or_quit();
        }
        let selected = screen
            .selected_chat()
            .map(|(id, title)| (id.to_owned(), title.to_owned()));
        match &mut screen.mode {
            ListMode::Rename(title) => match (command, code) {
                (None, KeyCode::Char(c)) if !ctrl => title.push(c),
                (Some(Command::DeleteBack), _) => drop(title.pop()),
                (Some(Command::Close), _) => screen.mode = ListMode::Browse,
                (Some(Command::Save), _) => {
                    let title = title.trim().to_owned();
                    screen.mode = ListMode::Browse;
                    if let (Some((id, _)), false) = (selected, title.is_empty()) {
                        return self.rename(id, title);
                    }
                }
                _ => {}
            },
            ListMode::ConfirmDelete => {
                screen.mode = ListMode::Browse;
                if let (Some(Command::Yes), Some((id, _))) = (command, selected) {
                    if id == self.chat.id {
                        // The answer still arriving would land in the new, empty chat.
                        if self.streaming.is_some() {
                            screen.error =
                                Some("Wait for the answer or press Ctrl-C first.".into());
                            return Action::None;
                        }
                        self.start_new_chat();
                    }
                    return Action::Chats(ChatsAction::Delete(id));
                }
            }
            ListMode::Browse => match command {
                Some(Command::Close) => self.chat_list = None,
                Some(Command::Up) => screen.selected = screen.selected.saturating_sub(1),
                Some(Command::Down) if screen.selected + 1 < screen.rows() => {
                    screen.selected += 1;
                }
                Some(Command::New) => return self.open_new(),
                Some(Command::Rename) => {
                    if let Some((_, title)) = selected {
                        screen.mode = ListMode::Rename(title);
                    }
                }
                Some(Command::Delete) if selected.is_some() => {
                    screen.mode = ListMode::ConfirmDelete;
                }
                Some(Command::Choose) => match selected {
                    None => return self.open_new(),
                    Some(_) if self.streaming.is_some() => {
                        screen.error = Some("Wait for the answer or press Ctrl-C first.".into());
                    }
                    Some((id, _)) => return Action::Chats(ChatsAction::Open(id)),
                },
                _ => {}
            },
        }
        Action::None
    }

    fn open_new(&mut self) -> Action {
        if self.streaming.is_some() {
            if let Some(screen) = self.chat_list.as_mut() {
                screen.error = Some("Wait for the answer or press Ctrl-C first.".into());
            }
            return Action::None;
        }
        self.chat_list = None;
        self.start_new_chat();
        Action::None
    }

    /// The current chat is renamed in memory and saved by the loop; another chat is
    /// renamed in its file.
    fn rename(&mut self, id: String, title: String) -> Action {
        if id == self.chat.id {
            self.chat.title = title.clone();
            self.dirty = true;
        }
        Action::Chats(ChatsAction::Rename { id, title })
    }

    /// Clears the screen for a new chat; the old one is already saved.
    pub fn start_new_chat(&mut self) {
        self.chat = Chat::new();
        self.lines.clear();
        self.push(Role::Info, "New chat.");
        self.dirty = false;
        self.tokens_per_sec = None;
        self.active_turn_start = None;
        // Context compaction also starts a fresh chat; keep messages queued during it.
        self.tools.new_chat();
    }

    pub fn on_chat_list(&mut self, result: Result<ChatList, String>) {
        let Some(screen) = self.chat_list.as_mut() else {
            return;
        };
        match result {
            Ok(list) => {
                screen.selected = screen.selected.min(list.chats.len());
                screen.list = Some(list);
                screen.error = None;
            }
            Err(error) => screen.error = Some(error),
        }
    }

    /// Shows a saved chat; its model becomes the chat's model.
    pub fn open_chat(&mut self, chat: Chat) {
        self.chat_list = None;
        self.lines.clear();
        self.push(Role::Info, format!("Resumed chat \"{}\".", chat.title));
        // Same rebuild as after a tool loop, so tool calls replay as they were sent.
        let shown: Vec<&ChatMessage> = chat
            .messages
            .iter()
            .filter(|m| matches!(m.role.as_str(), "user" | "assistant" | "tool"))
            .collect();
        let wire: Vec<_> = shown.iter().map(|m| m.to_wire()).collect();
        for (mut line, message) in lines_from_messages(&wire).into_iter().zip(shown) {
            line.time.clone_from(&message.time);
            self.lines.push(line);
        }
        self.tools.new_chat();
        if chat.model.is_some() {
            self.settings.model.clone_from(&chat.model);
            self.model_status = None;
        }
        self.chat = Chat {
            messages: Vec::new(),
            ..chat
        };
        self.dirty = false;
        self.tokens_per_sec = None;
    }

    /// The chat to save, if it changed and has at least one question. Clears `dirty`.
    pub fn take_save(&mut self) -> Option<Chat> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let messages: Vec<ChatMessage> = self
            .lines
            .iter()
            .filter_map(|line| {
                let mut message = match line.role {
                    Role::User => ChatMessage::new("user", line.text.clone()),
                    Role::Assistant if !line.text.is_empty() || !line.tool_calls.is_empty() => {
                        let mut message = ChatMessage::new("assistant", line.text.clone());
                        message.tool_calls = line.tool_calls.clone();
                        message
                    }
                    Role::Tool => {
                        let block = line.tool.as_ref()?;
                        let text = block.result.clone().unwrap_or_default();
                        let mut message = ChatMessage::new("tool", text);
                        message.tool_call_id = Some(block.call_id.clone());
                        message
                    }
                    _ => return None,
                };
                message.time.clone_from(&line.time);
                Some(message)
            })
            .collect();
        let first_question = messages.iter().find(|m| m.role == "user")?;
        if self.chat.title == NEW_CHAT_TITLE {
            self.chat.title = short_title(&first_question.content);
        }
        self.chat.model.clone_from(&self.settings.model);
        Some(Chat {
            messages,
            ..self.chat.clone()
        })
    }
}

/// First line of the question, at most `TITLE_CHARS` characters.
fn short_title(question: &str) -> String {
    let line = question.lines().next().unwrap_or("").trim();
    let mut title: String = line.chars().take(TITLE_CHARS).collect();
    if line.chars().count() > TITLE_CHARS {
        title.push_str("...");
    }
    title
}
