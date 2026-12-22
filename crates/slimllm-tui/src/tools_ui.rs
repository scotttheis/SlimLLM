//! MCP tools in the TUI (task 6.8): tool-call blocks in the chat, the approval modal, the
//! MCP screen (Ctrl-T) where tools are switched on and off for the current chat, and
//! rebuilding a finished turn from the tool loop's messages so it saves like it was sent.

use std::collections::HashSet;
use std::time::Duration;

use crossterm::event::KeyCode;
use slimllm_core::chat::{ToolCall, WireMessage};
use slimllm_mcp::client::{ServerStatus, ServerView};
use slimllm_mcp::toolloop::{Approval, ChatApprovals, LoopEvent, LoopOutcome, PendingCall};
use tokio::sync::oneshot;

use crate::app::{Action, App, ChatLine, Role};
use crate::keys::{self, Command, Context};

/// One tool call shown in the chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolBlock {
    pub call_id: String,
    pub name: String,
    pub arguments: String,
    /// `None` while it runs.
    pub result: Option<String>,
    pub is_error: bool,
    pub elapsed: Option<Duration>,
    /// Latest progress message from the server.
    pub progress: Option<String>,
}

/// A call waiting for the user's answer.
#[derive(Debug)]
pub struct ApprovalPrompt {
    pub call: PendingCall,
    pub respond: Option<oneshot::Sender<Approval>>,
}

#[derive(Debug, Default)]
pub struct ToolsState {
    /// `[[mcp]]` servers are configured.
    pub configured: bool,
    /// Server states; empty until the manager has started.
    pub servers: Vec<ServerView>,
    pub started: bool,
    /// Tools switched off for the current chat (`<server>__<tool>`).
    pub disabled: HashSet<String>,
    /// "Always this chat" answers.
    pub approvals: ChatApprovals,
    pub approval: Option<ApprovalPrompt>,
    /// Open MCP screen and the selected tool row.
    pub screen: Option<usize>,
    /// Tool blocks show arguments and the whole result.
    pub expanded: bool,
}

impl ToolsState {
    /// Every tool row of the MCP screen: (namespaced name, description).
    pub fn rows(&self) -> Vec<(String, String)> {
        self.servers
            .iter()
            .filter(|s| s.status == ServerStatus::Ready)
            .flat_map(|server| {
                server.tools.iter().map(|tool| {
                    let name = format!("{}__{}", server.name, tool.name);
                    (name, tool.description.as_deref().unwrap_or("").to_owned())
                })
            })
            .collect()
    }

    /// Ready tools that are switched on.
    pub fn enabled_count(&self) -> usize {
        self.rows()
            .iter()
            .filter(|(n, _)| !self.disabled.contains(n))
            .count()
    }

    /// Resets per-chat choices for a new or resumed chat.
    pub fn new_chat(&mut self) {
        self.disabled.clear();
        self.approvals = ChatApprovals::default();
    }
}

impl App {
    /// Keys while the approval modal is open.
    pub(crate) fn approval_key(&mut self, code: KeyCode, ctrl: bool) -> Action {
        let answer = match keys::command(Context::Approval, code, ctrl) {
            Some(Command::StopOrQuit) => return self.stop_or_quit(),
            Some(Command::ApproveOnce) => Approval::Once,
            Some(Command::ApproveAlways) => Approval::AlwaysThisChat,
            Some(Command::Deny) => Approval::Deny,
            _ => return Action::None,
        };
        if let Some(mut prompt) = self.tools.approval.take()
            && let Some(respond) = prompt.respond.take()
        {
            let _ = respond.send(answer);
        }
        Action::None
    }

    /// Keys on the MCP screen.
    pub(crate) fn mcp_key(&mut self, code: KeyCode, ctrl: bool) -> Action {
        let rows = self.tools.rows();
        let Some(selected) = self.tools.screen.as_mut() else {
            return Action::None;
        };
        match keys::command(Context::Mcp, code, ctrl) {
            Some(Command::StopOrQuit) => return self.stop_or_quit(),
            Some(Command::Close) => self.tools.screen = None,
            Some(Command::Up) => *selected = selected.saturating_sub(1),
            Some(Command::Down) if *selected + 1 < rows.len() => *selected += 1,
            Some(Command::Toggle) => {
                if let Some((name, _)) = rows.get(*selected)
                    && !self.tools.disabled.remove(name)
                {
                    self.tools.disabled.insert(name.clone());
                }
            }
            _ => {}
        }
        Action::None
    }

    pub(crate) fn on_loop_event(&mut self, event: LoopEvent) {
        match event {
            LoopEvent::Interjected { text, merged } => self.apply_interjection(text, merged),
            LoopEvent::Content(text) => {
                self.model_status = Some("loaded".into());
                match self.lines.last_mut() {
                    Some(line) if line.role == Role::Assistant => line.text.push_str(&text),
                    _ => self.push(Role::Assistant, text),
                }
            }
            LoopEvent::Notice(text) => self.push(Role::Info, text),
            LoopEvent::Tokens(tokens) => self.on_tokens(tokens),
            LoopEvent::CallStarted(call) => self.push_tool(ToolBlock {
                call_id: call.id,
                name: call.name,
                arguments: call.arguments,
                ..ToolBlock::default()
            }),
            LoopEvent::CallFinished {
                call,
                text,
                is_error,
                elapsed,
            } => {
                let running = self
                    .lines
                    .iter_mut()
                    .rev()
                    .find_map(|l| l.tool.as_mut().filter(|t| t.call_id == call.id));
                let finished = |block: &mut ToolBlock| {
                    block.result = Some(text.clone());
                    block.is_error = is_error;
                    block.elapsed = Some(elapsed);
                };
                match running {
                    Some(block) => finished(block),
                    None => {
                        let mut block = ToolBlock {
                            call_id: call.id,
                            name: call.name,
                            arguments: call.arguments,
                            ..ToolBlock::default()
                        };
                        finished(&mut block);
                        self.push_tool(block);
                    }
                }
            }
        }
    }

    /// Progress of the running call.
    pub(crate) fn on_progress(
        &mut self,
        progress: f64,
        total: Option<f64>,
        message: Option<String>,
    ) {
        let running = self
            .lines
            .iter_mut()
            .rev()
            .find_map(|l| l.tool.as_mut().filter(|t| t.result.is_none()));
        if let Some(block) = running {
            let amount = match total {
                Some(total) => format!("{progress}/{total}"),
                None => format!("{progress}"),
            };
            block.progress = Some(match message {
                Some(message) => format!("{message} ({amount})"),
                None => amount,
            });
        }
    }

    pub(crate) fn push_tool(&mut self, block: ToolBlock) {
        self.push(Role::Tool, String::new());
        if let Some(line) = self.lines.last_mut() {
            line.tool = Some(block);
        }
    }

    /// The turn is over: replace its live lines with the messages the loop sent, so the
    /// chat shows and saves exactly that conversation.
    pub(crate) fn finish_loop(&mut self, outcome: LoopOutcome, approvals: ChatApprovals) {
        let active_turn_start = self.active_turn_start.take();
        self.tools.approvals = approvals;
        if let Some(conversation) = outcome.compacted {
            return self.continue_compacted(&conversation, outcome.stopped);
        }
        let keep = active_turn_start.map_or_else(
            || {
                self.lines
                    .iter()
                    .rposition(|line| line.role == Role::User)
                    .map_or(0, |i| i + 1)
            },
            |start| start + 1,
        );
        // Keep the measured call times; the messages do not carry them.
        let times: Vec<(String, Option<Duration>)> = self.lines[keep..]
            .iter()
            .filter_map(|l| l.tool.as_ref().map(|t| (t.call_id.clone(), t.elapsed)))
            .collect();
        self.lines.truncate(keep);
        let mut replayed = lines_from_messages(&outcome.messages);
        for block in replayed.iter_mut().filter_map(|l| l.tool.as_mut()) {
            if let Some((_, elapsed)) = times.iter().find(|(id, _)| *id == block.call_id) {
                block.elapsed = *elapsed;
            }
        }
        self.lines.extend(replayed);
        self.scroll_back = 0;
        if let Some(why) = outcome.stopped {
            self.push(Role::Info, format!("Tool loop {why}."));
        }
    }
}

impl App {
    /// The loop compacted the context: its shorter conversation becomes a new chat, so
    /// the next message does not send the long one again. The old chat stays saved.
    fn continue_compacted(&mut self, conversation: &[WireMessage], stopped: Option<String>) {
        let tokens = self.counted_here();
        let system = self.chat.system_prompt.clone();
        let title = self.chat.title.clone();
        // The full chat, this turn's work included, is saved before it is replaced.
        self.old_chat = self.take_save();
        let approvals = self.tools.approvals.clone();
        let disabled = self.tools.disabled.clone();
        self.start_new_chat();
        self.tools.approvals = approvals;
        self.tools.disabled = disabled;
        self.chat.system_prompt = system;
        self.chat.title = title;
        self.lines = lines_from_messages(conversation);
        self.push(
            Role::Info,
            "Context compacted: older work was summarized. The full chat is still in /chats.",
        );
        if let Some(tokens) = tokens {
            self.on_tokens(tokens);
        }
        if let Some(why) = stopped {
            self.push(Role::Info, format!("Tool loop {why}."));
        }
        self.dirty = true;
    }
}

/// Chat lines for saved or sent messages; tool results get their call's name and
/// arguments from the assistant message that made the call.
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
                    ..ToolBlock::default()
                });
                line.text = String::new();
            }
            _ => continue,
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
#[path = "tools_ui_tests.rs"]
mod tests;
