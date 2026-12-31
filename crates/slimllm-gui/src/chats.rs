//! Saved chats in the GUI (task 8.5): the side panel's list, starting, opening, renaming
//! and deleting chats, and turning the window's lines into a `Chat` to save (same files as
//! the TUI, `slimllm-core::chats`).

use slimllm_core::chat::{ToolCall, WireMessage};
use slimllm_core::chats::{Chat, ChatList, ChatMessage, NEW_CHAT_TITLE};

use crate::state::{Action, ChatLine, GuiState, Role, ToolBlock};

/// Longest automatic title, taken from the first question.
const TITLE_CHARS: usize = 40;

/// An entry of a saved chat's "..." menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatMenu {
    Open,
    Rename,
    Delete,
}

impl GuiState {
    /// Why the chat menu is off right now, or `None`: chats cannot change while an answer
    /// streams.
    pub fn chat_menu_blocked(&self) -> Option<&'static str> {
        self.streaming.is_some().then_some(BUSY)
    }

    /// Applies a choice from a chat's menu. Rename starts the inline editor and Delete asks
    /// for confirmation (the row shows it); Open returns the action to load the chat.
    pub fn chat_menu(&mut self, id: &str, title: &str, choice: ChatMenu) -> Option<Action> {
        if let Some(reason) = self.chat_menu_blocked() {
            self.chats.error = Some(reason.into());
            return None;
        }
        match choice {
            ChatMenu::Open => self.open(id),
            ChatMenu::Rename => {
                self.chats.confirm_delete = None;
                self.chats.renaming = Some((id.to_owned(), title.to_owned()));
                None
            }
            ChatMenu::Delete => {
                self.chats.renaming = None;
                self.chats.confirm_delete = Some(id.to_owned());
                None
            }
        }
    }
}

/// Store work for the backend (it owns the chat store).
#[derive(Debug, PartialEq, Eq)]
pub enum ChatsAction {
    List,
    Open(String),
    Delete(String),
    /// Clear history: these saved chats.
    DeleteAll(Vec<String>),
    Rename {
        id: String,
        title: String,
    },
}

/// The side panel.
#[derive(Debug, Default)]
pub struct ChatsPanel {
    pub list: ChatList,
    pub error: Option<String>,
    /// Chat being renamed and the edited title.
    pub renaming: Option<(String, String)>,
    /// Chat waiting for delete confirmation.
    pub confirm_delete: Option<String>,
    /// The "Clear history" question is open.
    pub confirm_clear: bool,
}

const BUSY: &str = "Wait for the answer or press Stop first.";

impl GuiState {
    /// "New chat": the old one is already saved.
    pub fn new_chat(&mut self) -> Option<Action> {
        if self.streaming.is_some() {
            self.chats.error = Some(BUSY.into());
            return None;
        }
        self.start_new_chat();
        Some(Action::Chats(ChatsAction::List))
    }

    pub(crate) fn start_new_chat(&mut self) {
        self.avatar.history_open = false;
        self.avatar_view.closet_open = false;
        #[cfg(feature = "voice")]
        self.voice_stop_speaking();
        self.end_anonymous();
        // A summary still being written belongs to the chat that is left.
        self.context.compacting = None;
        self.chat = Chat::new();
        self.editing = None;
        self.lines.clear();
        self.push(Role::Info, "New chat.");
        self.dirty = false;
        self.tokens_per_sec = None;
        self.chats.error = None;
        self.tools.new_chat();
        self.switches.new_chat();
    }

    /// Clicking a chat in the list; refused while an answer streams.
    pub fn open(&mut self, id: &str) -> Option<Action> {
        if self.streaming.is_some() {
            self.chats.error = Some(BUSY.into());
            return None;
        }
        (id != self.chat.id).then(|| Action::Chats(ChatsAction::Open(id.to_owned())))
    }

    pub fn rename(&mut self, id: String, title: String) -> Option<Action> {
        let title = title.trim().to_owned();
        if title.is_empty() {
            return None;
        }
        if id == self.chat.id {
            self.chat.title.clone_from(&title);
            self.dirty = true;
        }
        Some(Action::Chats(ChatsAction::Rename { id, title }))
    }

    /// Confirmed delete. Deleting the open chat starts a new one.
    pub fn delete(&mut self, id: String) -> Option<Action> {
        if id == self.chat.id {
            if self.streaming.is_some() {
                self.chats.error = Some(BUSY.into());
                return None;
            }
            self.start_new_chat();
        }
        Some(Action::Chats(ChatsAction::Delete(id)))
    }

    /// Confirmed "Clear history": every listed chat goes and a new one starts.
    pub fn clear_history(&mut self) -> Option<Action> {
        if self.streaming.is_some() {
            self.chats.error = Some(BUSY.into());
            return None;
        }
        self.start_new_chat();
        self.chats.renaming = None;
        self.chats.confirm_delete = None;
        let ids = self.chats.list.chats.iter().map(|c| c.id.clone()).collect();
        Some(Action::Chats(ChatsAction::DeleteAll(ids)))
    }

    pub fn on_chat_list(&mut self, result: Result<ChatList, String>) {
        match result {
            Ok(list) => {
                self.chats.list = list;
                self.chats.error = None;
            }
            Err(error) => self.chats.error = Some(error),
        }
    }

    /// Shows a saved chat. Its saved model is the fallback when no model is active.
    pub fn open_chat(&mut self, chat: Chat) {
        self.avatar.history_open = false;
        self.avatar_view.closet_open = false;
        #[cfg(feature = "voice")]
        self.voice_stop_speaking();
        self.end_anonymous();
        self.context.compacting = None;
        self.editing = None;
        self.lines.clear();
        self.push(Role::Info, format!("Resumed chat \"{}\".", chat.title));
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
        if chat.model.is_some()
            && !self.model_list.keep_selection
            && !self.model_list.op_running
            && !crate::models::is_active(self.model_status.as_deref())
        {
            self.settings.model.clone_from(&chat.model);
            self.model_status = self.listed_status();
        }
        self.chat = Chat {
            messages: Vec::new(),
            ..chat
        };
        self.dirty = false;
        self.tokens_per_sec = None;
        self.chats.error = None;
        self.tools.new_chat();
        self.switches.new_chat();
    }

    /// The chat to save, if it changed and has at least one question. Clears `dirty`.
    pub fn take_save(&mut self) -> Option<Chat> {
        if !std::mem::take(&mut self.dirty) || self.anonymous {
            return None;
        }
        let messages = self.current_messages();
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

    /// Files were picked for import: queue the readable chats (the backend saves them).
    pub fn on_import_picked(&mut self, chats: Vec<Chat>, problems: Vec<String>) {
        let count = chats.len();
        self.import_queue.extend(chats);
        let mut message = match count {
            0 if problems.is_empty() => None,
            0 => Some("Nothing imported.".to_owned()),
            1 => Some("Imported 1 chat.".to_owned()),
            n => Some(format!("Imported {n} chats.")),
        };
        if let Some(first) = problems.first() {
            let note = format!("{} file(s) failed: {first}", problems.len());
            message = Some(message.map_or(note.clone(), |m| format!("{m} {note}")));
        }
        self.import_message = message;
    }

    /// The window's lines as saved messages.
    pub(crate) fn current_messages(&self) -> Vec<ChatMessage> {
        self.lines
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
            .collect()
    }
}

/// Lines for messages as the model saw them: tool results are joined to their calls by id.
pub fn lines_from_messages(messages: &[WireMessage]) -> Vec<ChatLine> {
    let mut calls: Vec<&ToolCall> = Vec::new();
    let mut lines = Vec::new();
    for message in messages {
        let mut line = ChatLine::new(Role::Info, message.content.clone());
        match message.role.as_str() {
            "user" => line.role = Role::User,
            "assistant" => {
                line.role = Role::Assistant;
                line.tool_calls = message.tool_calls.clone();
                calls.extend(message.tool_calls.iter());
            }
            "tool" => {
                let id = message.tool_call_id.clone().unwrap_or_default();
                let call = calls.iter().find(|c| c.id == id);
                line.role = Role::Tool;
                line.tool = Some(ToolBlock {
                    name: call.map(|c| c.function.name.clone()).unwrap_or_default(),
                    arguments: call
                        .map(|c| c.function.arguments.clone())
                        .unwrap_or_default(),
                    call_id: id,
                    is_error: message.content.starts_with("Error:"),
                    result: Some(message.content.clone()),
                    elapsed: None,
                    progress: None,
                });
                line.text = String::new();
            }
            _ => continue,
        }
        lines.push(line);
    }
    lines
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

#[cfg(test)]
#[path = "chats_tests.rs"]
mod tests;
