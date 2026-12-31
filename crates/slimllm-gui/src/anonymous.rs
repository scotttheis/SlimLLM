//! The Anonymous button: a chat that is never written to disk and is gone once it ends.
//!
//! What it keeps out of reach is what would leave a trace: the saved chats, exports, Images
//! (which stores its prompts), Internet searches, and Access to files and commands. Voice
//! never writes sound to disk; ending the chat silences it and drops what it still had to say.

use slimllm_core::chat_tools::Switch;

use crate::state::{Action, GuiState, Role};

pub(crate) const STARTED: &str = "Anonymous chat. Nothing in it is saved, and it is gone for good \
    when you end it.";
pub(crate) const NOT_SAVED: &str = "An anonymous chat is never saved.";
pub(crate) const NO_PICTURES: &str =
    "Not in an anonymous chat: Images saves its pictures and their prompts.";
pub(crate) const NO_INTERNET: &str =
    "Off in an anonymous chat: a search would send your words to other computers.";
pub(crate) const NO_ACCESS: &str =
    "Off in an anonymous chat: files and commands would leave traces of it.";

impl GuiState {
    /// Why the button cannot be used now, or `None`.
    pub(crate) fn anonymous_blocked(&self) -> Option<&'static str> {
        if self.streaming.is_some() {
            Some("Wait for the answer or press Stop first.")
        } else if self.context.compacting.is_some() {
            Some("Wait until the chat is compacted.")
        } else {
            None
        }
    }

    /// The button: starts an anonymous chat, or ends the one that is open.
    pub(crate) fn toggle_anonymous(&mut self) -> Option<Action> {
        if self.anonymous_blocked().is_some() {
            return None;
        }
        let start = !self.anonymous;
        // Starting a chat ends an anonymous one.
        let action = self.new_chat()?;
        if start {
            self.anonymous = true;
            self.lines.clear();
            self.push(Role::Info, STARTED);
        }
        Some(action)
    }

    /// Asked for over MCP; an answer that is being written is not cut off.
    pub(crate) fn switch_anonymous(&mut self, switch: Switch) -> Option<Action> {
        let on = switch.anonymous?;
        (on != self.anonymous)
            .then(|| self.toggle_anonymous())
            .flatten()
    }

    /// Another chat takes the place of this one: forgets everything about an anonymous one.
    pub(crate) fn end_anonymous(&mut self) {
        if !std::mem::take(&mut self.anonymous) {
            return;
        }
        self.lines.clear();
        self.input.clear();
        self.editing = None;
        self.dirty = false;
        self.chat = slimllm_core::chats::Chat::new();
        self.context = Default::default();
        self.reply_tags = None;
        self.picture_change = None;
        self.export.message = None;
        self.avatar_view.lips.clear();
        self.forget_typing = true;
        #[cfg(feature = "voice")]
        self.voice.forget();
    }
}

#[cfg(test)]
#[path = "anonymous_tests.rs"]
mod tests;
