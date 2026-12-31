//! The `.MD` and Assistant buttons: what they remember, whether they are lit, and what they
//! put in front of the model. Lit is never saved: every new chat, reopened chat and app
//! restart begins with both off. The agents file's text goes into the request only, never
//! into the chat.

use std::path::PathBuf;

use slimllm_core::chat::WireMessage;
use slimllm_core::chat_tools::{self, ChatTools, Switch};
use slimllm_mcp::computer::assistant_instructions;

use crate::state::{Action, GuiState, Role, Tool};

/// What the model in the Assistant tab is told while the Access button is off. Without it, it
/// tries other tools for files, or says that a tool is missing. It must also say when to keep
/// quiet: a model once mentioned the button while the character changed into pajamas.
const NO_ACCESS: &str = "The user's Access button is off, so you cannot use this computer's \
    files, folders, programs or commands now, even if you did earlier in this chat. Never \
    bring this up yourself: small talk, playing along, and your own clothes, movements and \
    feelings have nothing to do with it. Only if the user's latest message asks for something \
    on this computer, do not try other tools and do not talk about missing tools; say in one \
    sentence that they can click Access in the right pane and ask again.";

#[derive(Debug, Default)]
pub struct ChatSwitches {
    /// `.MD` is lit.
    pub md: bool,
    /// The Assistant button is lit. On its own this gives nothing: ask
    /// [`GuiState::full_access`], which also needs the Assistant tab.
    pub assistant: bool,
    /// The chosen file and the Assistant's name (`chat_tools.json`).
    pub tools: ChatTools,
    /// Where they are saved; `None` keeps them for this run only.
    pub data_dir: Option<PathBuf>,
    /// The folder Assistant starts in (`[client] work_dir`).
    pub work_dir: PathBuf,
    /// The Assistant's name while it is being typed.
    pub renaming: Option<String>,
    /// The agents file as read for the request about to be built.
    text: Option<String>,
}

impl ChatSwitches {
    /// A new or reopened chat starts with both buttons off.
    pub fn new_chat(&mut self) {
        self.md = false;
        self.assistant = false;
        self.text = None;
    }

    /// The choices may have been changed by MCP or another window.
    fn reload(&mut self) {
        if let Some(dir) = &self.data_dir {
            self.tools = ChatTools::load(dir);
        }
    }

    fn save(&self) -> std::io::Result<()> {
        self.data_dir
            .as_ref()
            .map_or(Ok(()), |dir| self.tools.save(dir))
    }
}

impl GuiState {
    /// Whether a message sent now may use this computer: the button is lit and the message
    /// comes from the Assistant tab. An answer already running keeps what it was sent with.
    pub fn full_access(&self) -> bool {
        self.switches.assistant && self.tool == Tool::Assistant && !self.anonymous
    }

    /// The app's data folder, when the model that answers may move the character: a message
    /// from the Assistant tab with an avatar that is not paused.
    pub(crate) fn avatar_moves(&self) -> Option<PathBuf> {
        let may = self.tool == Tool::Assistant
            && self.avatar.source().is_some()
            && !self.avatar_view.hands_off
            && !self.avatar_view.paused;
        self.switches.data_dir.clone().filter(|_| may)
    }

    pub fn load_chat_tools(&mut self, data_dir: PathBuf, work_dir: PathBuf) {
        // A request left from before this window opened must not light a button.
        chat_tools::take_switch_request(&data_dir);
        self.switches.data_dir = Some(data_dir);
        self.switches.work_dir = work_dir;
        self.switches.reload();
    }

    /// What the agents-file button is called in the tab that is showing.
    pub(crate) fn md_label(&self) -> &'static str {
        if self.tool == Tool::Assistant {
            "Agents.md"
        } else {
            ".MD"
        }
    }

    /// A click on `.MD`: the first one asks for the file, later ones switch it on or off.
    pub fn md_clicked(&mut self) -> Option<Action> {
        self.switches.reload();
        if self.switches.md {
            self.switches.md = false;
            return None;
        }
        if self.switches.tools.agents_file.is_none() {
            return Some(Action::PickAgentsFile);
        }
        self.switch_md(true);
        None
    }

    /// Lights `.MD` if the chosen file can be read.
    fn switch_md(&mut self, on: bool) {
        self.switches.md = false;
        if !on {
            return;
        }
        let Some(path) = self.switches.tools.agents_file.clone() else {
            self.push(
                Role::Info,
                "Choose your agents file first: Tools > Change file.",
            );
            return;
        };
        match chat_tools::read_agents(&path) {
            Ok(_) => self.switches.md = true,
            Err(error) => self.md_failed(&error),
        }
    }

    fn md_failed(&mut self, error: &str) {
        self.switches.md = false;
        let button = self.md_label();
        self.push(
            Role::Info,
            format!("{error}. {button} is now off; pick the file again under Tools > Change file."),
        );
    }

    /// The file dialog closed. A chosen file is remembered and switched on.
    pub(crate) fn on_agents_file(&mut self, picked: Option<PathBuf>) {
        let Some(path) = picked else {
            return;
        };
        self.switches.reload();
        self.switches.tools.agents_file = Some(path);
        if let Err(error) = self.switches.save() {
            self.push(Role::Info, format!("Could not remember the file: {error}"));
        }
        self.switch_md(true);
    }

    pub fn forget_agents_file(&mut self) {
        self.switches.reload();
        self.switches.tools.agents_file = None;
        self.switches.md = false;
        if let Err(error) = self.switches.save() {
            self.push(Role::Info, format!("Could not forget the file: {error}"));
        }
    }

    pub fn finish_rename_assistant(&mut self, keep: bool) {
        let Some(name) = self.switches.renaming.take() else {
            return;
        };
        if !keep {
            return;
        }
        self.switches.reload();
        self.switches.tools.rename_assistant(&name);
        if let Err(error) = self.switches.save() {
            self.push(Role::Info, format!("Could not save the name: {error}"));
        }
    }

    /// What MCP asked for (`set_chat_tools`).
    pub(crate) fn apply_switch(&mut self, switch: Switch) {
        self.switches.reload();
        if let Some(on) = switch.assistant {
            self.switches.assistant = on;
            if on {
                self.select_tool(Tool::Assistant);
            }
        }
        match switch.md {
            Some(on) => self.switch_md(on),
            None if self.switches.tools.agents_file.is_none() => self.switches.md = false,
            None => {}
        }
    }

    /// Call before anything is changed for a request. Reads the agents file fresh; `false`
    /// means a message was shown and nothing may be sent.
    pub(crate) fn agents_ready(&mut self) -> bool {
        self.switches.text = None;
        if !self.switches.md {
            return true;
        }
        self.switches.reload();
        let Some(path) = self.switches.tools.agents_file.clone() else {
            self.switches.md = false;
            return true;
        };
        let text = match chat_tools::read_agents(&path) {
            Ok(text) => text,
            Err(error) => {
                self.md_failed(&error);
                return false;
            }
        };
        // Known once the model is loaded; before that the engine itself refuses what does
        // not fit (see `Reply::Failed`).
        if let Some(size) = self.context.measured.map(|c| c.size)
            && let Some(warning) = chat_tools::too_big(&text, size)
        {
            self.switches.md = false;
            let button = self.md_label();
            self.push(
                Role::Info,
                format!("{warning} Nothing was sent, and {button} is now off."),
            );
            return false;
        }
        self.switches.text = Some(chat_tools::agents_instructions(&path, &text));
        true
    }

    /// What goes in front of the conversation for the lit buttons.
    pub(crate) fn switch_instructions(&mut self) -> Option<String> {
        let agents = self.switches.text.take();
        let assistant = if self.full_access() {
            Some(assistant_instructions(&self.switches.work_dir))
        } else {
            let click = "they can click Access in the right pane and ask again";
            let words = if self.anonymous {
                NO_ACCESS.replace(click, "Access does not work in an anonymous chat")
            } else {
                NO_ACCESS.to_owned()
            };
            (self.tool == Tool::Assistant).then_some(words)
        };
        let avatar = self.avatar_moves();
        let avatar = avatar.map(|_| {
            let tools = slimllm_mcp::server_avatar_tools::INSTRUCTIONS;
            format!("{tools} {}", slimllm_core::feelings::instructions())
        });
        // Only with the tools, and never what is worn now.
        let closet = avatar.as_ref().and(self.avatar_view.closet_words());
        let parts = assistant.into_iter().chain(avatar).chain(closet);
        let parts = parts.chain(agents);
        let parts: Vec<String> = parts.collect();
        (!parts.is_empty()).then(|| parts.join("\n\n"))
    }
}

/// Puts `instructions` first, merged with the chat's own system prompt (some chat templates
/// accept only one system message).
pub(crate) fn prepend(messages: &mut Vec<WireMessage>, instructions: &str) {
    match messages.first_mut() {
        Some(first) if first.role == "system" => {
            first.content = format!("{instructions}\n\n{}", first.content);
        }
        _ => messages.insert(0, WireMessage::new("system", instructions)),
    }
}

#[cfg(test)]
#[path = "chat_switches_tests.rs"]
mod tests;
