//! What the event loop hands back to the app: replies of the running request (stream
//! events, tool-loop events, approvals, errors) and the end of a turn.

use slimllm_core::chat::StreamEvent;

use crate::app::{App, ApprovalPrompt, Reply, Role};

impl App {
    pub fn on_reply(&mut self, id: u64, reply: Reply) {
        let reply = match reply {
            Reply::Models(result) => return self.on_models(result),
            Reply::Mcp(servers) => {
                self.tools.started = true;
                self.tools.servers = servers;
                return;
            }
            Reply::Progress {
                progress,
                total,
                message,
            } => {
                return self.on_progress(progress, total, message);
            }
            Reply::Resource(result) => return self.on_resource(result),
            Reply::ServerRequest(request) => return self.server_requests.push(request),
            Reply::Prompt(result) => return self.on_prompt(result),
            Reply::Notice(text) => {
                self.push(Role::Info, text);
                return;
            }
            Reply::Context(measured, show) => return self.on_context(measured, show),
            other => other,
        };
        if self.streaming != Some(id) {
            // From a cancelled request; an approval it waits for is answered "deny".
            return;
        }
        match reply {
            // Handled above; plain requests carry no `tools`, so no tool-call deltas.
            Reply::Models(_)
            | Reply::Mcp(_)
            | Reply::Progress { .. }
            | Reply::Resource(_)
            | Reply::ServerRequest(_)
            | Reply::Prompt(_)
            | Reply::Notice(_)
            | Reply::Context(..)
            | Reply::Event(StreamEvent::ToolCallDelta { .. }) => {}
            Reply::Compacted(result) => self.finish_compact(result),
            Reply::Interjected { text, merged } => self.apply_interjection(text, merged),
            Reply::Loop(event) => self.on_loop_event(event),
            Reply::Approve(call, respond) => {
                self.tools.approval = Some(ApprovalPrompt {
                    call,
                    respond: Some(respond),
                });
            }
            Reply::LoopDone(outcome, approvals) => {
                self.streaming = None;
                self.dirty = true;
                self.tokens_per_sec = outcome.finish.tokens_per_sec;
                let cut_off = outcome.finish.finish_reason.as_deref() == Some("length");
                self.finish_loop(outcome, approvals);
                self.move_unconfirmed_interjections_after_reply();
                if cut_off {
                    self.push(
                        Role::Info,
                        "The answer was cut off (token or context limit reached).",
                    );
                }
            }
            Reply::ModelChosen(model) => self.settings.model = Some(model),
            Reply::Event(StreamEvent::Content(text)) => {
                // Text arrives only from a loaded model.
                self.model_status = Some("loaded".into());
                if let Some(line) = self.lines.last_mut() {
                    line.text.push_str(&text);
                }
            }
            Reply::Event(StreamEvent::Tokens(tokens)) => self.on_tokens(tokens),
            Reply::Event(StreamEvent::Done(finish)) => {
                self.streaming = None;
                self.active_turn_start = None;
                self.dirty = true;
                self.tokens_per_sec = finish.tokens_per_sec;
                self.move_unconfirmed_interjections_after_reply();
                if finish.finish_reason.as_deref() == Some("length") {
                    self.push(
                        Role::Info,
                        "The answer was cut off (token or context limit reached).",
                    );
                }
            }
            Reply::Failed(error) => {
                self.end_without_answer();
                let full = error.contains("exceeds the available context size");
                self.push(Role::Info, format!("Error: {error}"));
                if full {
                    self.push(
                        Role::Info,
                        "The context is full. Type /compact to shorten it, or /clear.",
                    );
                }
            }
        }
    }

    /// A message waiting for a compaction that did not happen goes back into the box.
    pub(crate) fn return_pending(&mut self) {
        if let Some(message) = self.pending.take()
            && self.input.is_empty()
        {
            self.cursor = message.chars().count();
            self.input = message;
        }
    }

    /// Applies a message after the worker has placed it in the request history.
    pub(crate) fn apply_interjection(&mut self, text: String, merged: bool) {
        if let Some(at) = self
            .pending_interjections
            .iter()
            .position(|queued| queued == &text)
        {
            self.pending_interjections.remove(at);
        }

        let empty_answer = self
            .lines
            .last()
            .is_some_and(|line| line.role == Role::Assistant && line.text.is_empty());
        if empty_answer {
            self.lines.pop();
        }

        if merged {
            if let Some(user) = self
                .lines
                .iter_mut()
                .rev()
                .find(|line| line.role == Role::User)
            {
                append_message(&mut user.text, &text);
            } else {
                self.push(Role::User, text);
            }
        } else {
            self.push(Role::User, text);
        }
        self.push(Role::Assistant, "");
        self.dirty = true;
    }

    /// If the worker finished before accepting a queued note, run it as the next turn.
    pub(crate) fn move_unconfirmed_interjections_after_reply(&mut self) {
        let mut waiting = std::mem::take(&mut self.pending_interjections);
        waiting.append(&mut self.after_reply);
        self.after_reply = waiting;
    }

    /// Esc while answering: keep any partial answer, or put the question back to retry.
    pub fn cancel(&mut self) {
        self.end_without_answer();
        self.push(Role::Info, "Cancelled.");
    }

    /// Ends the request. If no answer text arrived, the unanswered question goes back into
    /// the input box, so the history keeps alternating user and assistant turns (some chat
    /// templates reject two user turns in a row).
    pub(crate) fn end_without_answer(&mut self) {
        let draft = std::mem::take(&mut self.input);
        let mut queued: Vec<String> = self.pending_interjections.drain(..).collect();
        queued.extend(self.after_reply.drain(..));
        self.streaming = None;
        self.active_turn_start = None;
        self.return_pending();
        // Dropping the sender answers a waiting approval with "deny".
        self.tools.approval = None;
        // A partial answer is kept and saved; an empty one is removed below.
        self.dirty = true;
        // A turn with tool calls is only valid complete (calls need their results), so an
        // interrupted one is removed and the question goes back into the input box.
        let user = self.lines.iter().rposition(|l| l.role == Role::User);
        if let Some(at) = user
            && self.lines[at..].iter().any(|l| l.role == Role::Tool)
        {
            let question = self.lines[at].text.clone();
            self.lines.truncate(at);
            self.input = question;
            self.cursor = self.input_len();
        } else {
            let empty_answer = self
                .lines
                .last()
                .is_some_and(|l| l.role == Role::Assistant && l.text.is_empty());
            if empty_answer {
                self.lines.pop();
                if self.lines.last().is_some_and(|l| l.role == Role::User)
                    && let Some(question) = self.lines.pop()
                {
                    self.input = question.text;
                    self.cursor = self.input_len();
                }
            }
        }

        let mut restore = Vec::new();
        if !self.input.is_empty() {
            restore.push(std::mem::take(&mut self.input));
        }
        restore.extend(queued.into_iter().filter(|message| !message.is_empty()));
        if !draft.is_empty() {
            restore.push(draft);
        }
        self.input = restore.join("\n\n");
        self.cursor = self.input_len();
        self.anchor = None;
        self.chat_selection = None;
    }
}

fn append_message(existing: &mut String, added: &str) {
    if !existing.is_empty() {
        existing.push_str("\n\n");
    }
    existing.push_str(added);
}
