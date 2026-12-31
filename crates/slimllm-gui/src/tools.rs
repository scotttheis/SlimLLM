//! MCP tools in the GUI (task 8.7): server states, the
//! approval modal, tool-call blocks, and rebuilding a finished turn from the tool loop's
//! messages so it is shown and saved exactly as it was sent. Tool results are untrusted
//! data (the project plan Rule 16): they are shown and sent back to the model, nothing else.

use std::time::Duration;

use slimllm_mcp::client::{ServerStatus, ServerView};
use slimllm_mcp::toolloop::{Approval, ChatApprovals, LoopEvent, LoopOutcome, PendingCall};
use tokio::sync::oneshot;

use crate::chats::lines_from_messages;
use crate::state::{GuiState, Role, ToolBlock};

/// A call waiting for the user's answer. Dropping it answers "deny".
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
    /// "Always this chat" answers.
    pub approvals: ChatApprovals,
    pub approval: Option<ApprovalPrompt>,
}

impl ToolsState {
    /// Resets per-chat choices for a new or resumed chat.
    pub fn new_chat(&mut self) {
        self.approvals = ChatApprovals::default();
    }

    /// For the status bar.
    pub fn summary(&self) -> String {
        if !self.configured {
            return "MCP off".into();
        }
        if !self.started {
            return "MCP starting".into();
        }
        let ok = self
            .servers
            .iter()
            .filter(|s| s.status == ServerStatus::Ready)
            .count();
        let failed = self
            .servers
            .iter()
            .filter(|s| matches!(s.status, ServerStatus::Failed(_)))
            .count();
        let idle = self
            .servers
            .iter()
            .filter(|s| s.status == ServerStatus::Idle)
            .count();
        if ok == 0 && failed == 0 && idle > 0 {
            let s = if idle == 1 { "" } else { "s" };
            return format!("MCP {idle} app{s}");
        }
        let mut text = format!("MCP {ok} ok");
        if failed > 0 {
            text.push_str(&format!(", {failed} failed"));
        }
        let tools: usize = self.servers.iter().map(|s| s.tools.len()).sum();
        format!("{text}, {tools} tools")
    }
}

impl GuiState {
    /// The user's answer in the approval modal.
    pub fn answer_approval(&mut self, answer: Approval) {
        if let Some(mut prompt) = self.tools.approval.take()
            && let Some(respond) = prompt.respond.take()
        {
            let _ = respond.send(answer);
        }
    }

    pub(crate) fn on_loop_event(&mut self, event: LoopEvent) {
        match event {
            LoopEvent::Content(text) => {
                self.model_status = Some("loaded".into());
                let text = self.feel(&text, false);
                if text.is_empty() {
                    return;
                }
                #[cfg(feature = "voice")]
                self.voice_speak_delta(&text);
                match self.lines.last_mut() {
                    Some(line) if line.role == Role::Assistant => line.text.push_str(&text),
                    _ => self.push(Role::Assistant, text),
                }
                self.avatar_hears(false);
            }
            // The desktop app uses the ordinary tool loop; only the TUI can send this.
            LoopEvent::Interjected { .. } => {}
            LoopEvent::Notice(text) => self.push(Role::Info, text),
            LoopEvent::Tokens(used) => self.on_tokens(used),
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
                let finished = |block: &mut ToolBlock| {
                    block.result = Some(text.clone());
                    block.is_error = is_error;
                    block.elapsed = Some(elapsed);
                };
                let running = self
                    .lines
                    .iter_mut()
                    .rev()
                    .find_map(|l| l.tool.as_mut().filter(|t| t.call_id == call.id));
                match running {
                    Some(block) => finished(block),
                    // Denied or refused calls never started.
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

    fn push_tool(&mut self, block: ToolBlock) {
        self.push(Role::Tool, String::new());
        if let Some(line) = self.lines.last_mut() {
            line.tool = Some(block);
        }
    }

    /// The turn is over: replace its live lines with the messages the loop sent, so the
    /// chat shows and saves exactly that conversation.
    pub(crate) fn finish_loop(&mut self, outcome: LoopOutcome, approvals: ChatApprovals) {
        let keep = self.answer_start;
        // Keep the measured call times; the messages do not carry them.
        let times: Vec<(String, Option<Duration>)> = self.lines[keep..]
            .iter()
            .filter_map(|l| l.tool.as_ref().map(|t| (t.call_id.clone(), t.elapsed)))
            .collect();
        // Summarized on the way: the shorter conversation goes on as a chat of its own, and
        // the one saved so far stays in the list.
        let messages = match outcome.compacted {
            Some(all) => {
                self.start_shorter_chat();
                all
            }
            None => {
                self.lines.truncate(keep);
                outcome.messages
            }
        };
        // After the above, which starts them over.
        self.tools.approvals = approvals;
        let mut replayed = lines_from_messages(&messages);
        self.without_tags(&mut replayed);
        for block in replayed.iter_mut().filter_map(|l| l.tool.as_mut()) {
            if let Some((_, elapsed)) = times.iter().find(|(id, _)| *id == block.call_id) {
                block.elapsed = *elapsed;
            }
        }
        self.lines.extend(replayed);
        if let Some(why) = outcome.stopped {
            self.push(Role::Info, format!("Tool loop {why}."));
        }
    }
}

#[cfg(test)]
#[path = "tools_tests.rs"]
pub(crate) mod tests;
