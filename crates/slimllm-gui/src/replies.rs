//! Applying background replies to the state: stream and tool-loop events, approvals,
//! errors, the end of an answer.

use slimllm_core::chat::StreamEvent;

use crate::state::{GuiState, Reply, Role};
use crate::tools::ApprovalPrompt;

const CUT_OFF: &str = "The answer was cut off (token or context limit reached).";

impl GuiState {
    #[cfg(feature = "audio")]
    pub fn on_audio_book_reply(&mut self, reply: crate::audio_book::BookReply) {
        match reply {
            crate::audio_book::BookReply::ImportFinished(mut result) => {
                if result.is_ok()
                    && let Some(reason) = crate::audio_guard::replace_book_blocked(&self.audio)
                {
                    result = Err(format!("{reason}; the new book was not opened."));
                }
                if result.is_ok() {
                    self.audio.words.changed_line_ids.clear();
                }
                let opened = result.is_ok();
                self.audio.book.finish_import(result);
                let picked = self.audio.narrators.picked_usable().map(str::to_owned);
                if opened && let Some(name) = picked {
                    // Assigning clears the message line, which says how many lines came in.
                    let imported = self.audio.book.message.take();
                    if self.audio.book.assign_narrator(&name).is_ok() {
                        self.audio.book.message = imported;
                    }
                }
            }
            crate::audio_book::BookReply::ImportCancelled => self.audio.book.cancel_import(),
        }
    }

    pub fn on_reply(&mut self, id: u64, reply: Reply) {
        let reply = match reply {
            Reply::Models(result) => {
                self.on_models(result);
                self.preselect_starter();
                return;
            }
            Reply::ModelOp {
                load,
                model,
                result,
            } => return self.on_model_op(load, &model, result),
            Reply::ModelsFolder(result) => return self.on_models_folder(result),
            Reply::Context(result) => return self.on_context(result),
            Reply::Compacted(result) => return self.on_compacted(id, result),
            Reply::Engine(event) => return self.on_engine(&event),
            Reply::Hub(reply) => {
                self.hub.on_reply(reply);
                self.preselect_starter();
                return;
            }
            Reply::CliOpened(result) => {
                self.cli_note = Some(result);
                return;
            }
            Reply::Released(released) => return self.on_released(released),
            Reply::AgentsFile(picked) => return self.on_agents_file(picked),
            Reply::Image(reply) => return self.on_image_reply(reply),
            Reply::Update(reply) => return self.update.on_reply(reply),
            #[cfg(feature = "audio")]
            Reply::Audio(reply) => return self.on_audio_reply(reply),
            #[cfg(feature = "audio")]
            Reply::AudioBook(reply) => return self.on_audio_book_reply(reply),
            Reply::ImportPicked { chats, problems } => {
                return self.on_import_picked(chats, problems);
            }
            Reply::Mcp(servers) => {
                self.tools.started = true;
                self.tools.servers = servers;
                return;
            }
            Reply::Progress {
                progress,
                total,
                message,
            } => return self.on_progress(progress, total, message),
            Reply::ServerRequest(request) => return self.server_requests.push(request),
            other => other,
        };
        if self.streaming != Some(id) {
            // From a cancelled request; an approval it waits for is answered "deny" when
            // its sender is dropped here.
            return;
        }
        match reply {
            // Handled above; plain requests carry no `tools`, so no tool-call deltas.
            Reply::Models(_)
            | Reply::ModelOp { .. }
            | Reply::ModelsFolder(_)
            | Reply::Context(_)
            | Reply::Compacted(_)
            | Reply::Engine(_)
            | Reply::Setup(_)
            | Reply::Hub(_)
            | Reply::CliOpened(_)
            | Reply::Released(_)
            | Reply::AgentsFile(_)
            | Reply::ImportPicked { .. }
            | Reply::Mcp(_)
            | Reply::Progress { .. }
            | Reply::ChatActivity(..)
            | Reply::Update(_)
            | Reply::ServerRequest(_)
            | Reply::Event(StreamEvent::ToolCallDelta { .. }) => {}
            Reply::Event(StreamEvent::Tokens(used)) => self.on_tokens(used),
            Reply::Image(_) => {}
            #[cfg(feature = "audio")]
            Reply::Audio(_) => {}
            #[cfg(feature = "audio")]
            Reply::AudioBook(_) => {}
            Reply::ModelChosen(model) => self.settings.model = Some(model),
            Reply::Event(StreamEvent::Content(text)) => {
                // Text arrives only from a loaded model.
                self.model_status = Some("loaded".into());
                let text = self.feel(&text, false);
                #[cfg(feature = "voice")]
                self.voice_speak_delta(&text);
                if let Some(line) = self.lines.last_mut() {
                    line.text.push_str(&text);
                }
                self.avatar_hears(false);
            }
            Reply::Event(StreamEvent::Done(finish)) => {
                self.feel_end();
                #[cfg(feature = "voice")]
                self.voice_end_answer(self.streaming);
                self.avatar_hears(true);
                self.answer_end = slimllm_avatar::Mood::Finished;
                self.streaming = None;
                self.continuing_answer = false;
                self.dirty = true;
                self.tokens_per_sec = finish.tokens_per_sec;
                if finish.finish_reason.as_deref() == Some("length") {
                    self.push(Role::Info, CUT_OFF);
                }
            }
            Reply::Loop(event) => self.on_loop_event(event),
            Reply::Approve(call, respond) => {
                self.tools.approval = Some(ApprovalPrompt {
                    call,
                    respond: Some(respond),
                });
            }
            Reply::LoopDone(outcome, approvals) => {
                self.feel_end();
                #[cfg(feature = "voice")]
                self.voice_end_answer(self.streaming);
                self.avatar_hears(true);
                self.answer_end = slimllm_avatar::Mood::Finished;
                self.streaming = None;
                self.dirty = true;
                self.tokens_per_sec = outcome.finish.tokens_per_sec;
                let cut_off = outcome.finish.finish_reason.as_deref() == Some("length");
                self.finish_loop(outcome, approvals);
                if cut_off {
                    self.push(Role::Info, CUT_OFF);
                }
            }
            Reply::Failed(error) => {
                self.end_without_answer();
                self.answer_end = slimllm_avatar::Mood::Error;
                self.push(Role::Info, format!("Error: {error}"));
                if self.switches.md && error.contains("exceeds the available context size") {
                    self.switches.md = false;
                    let button = self.md_label();
                    self.push(
                        Role::Info,
                        format!("Your agents file is too big for this model's memory. {button} is now off."),
                    );
                }
            }
        }
    }

    /// Stop while answering: keep any partial answer, or put the question back to retry.
    pub fn cancel(&mut self) {
        if self.streaming.is_none() {
            return;
        }
        self.end_without_answer();
        self.push(Role::Info, "Cancelled.");
    }

    /// Ends the request. If no answer text arrived, the unanswered question goes back into
    /// the input box, so the history keeps alternating user and assistant turns (some chat
    /// templates reject two user turns in a row).
    pub(crate) fn end_without_answer(&mut self) {
        self.answer_end = Default::default();
        self.streaming = None;
        // Dropping the sender answers a waiting approval with "deny".
        self.tools.approval = None;
        // A partial answer is kept and saved; an empty one is removed below.
        self.dirty = true;
        // A continuation cannot start new tool calls. Existing tool history and the
        // saved answer prefix remain valid even if generation fails or is stopped.
        if std::mem::take(&mut self.continuing_answer) {
            return;
        }
        // A turn with tool calls is only valid complete (calls need their results), so an
        // interrupted one is removed and the question goes back into the input box.
        let user = self.lines.iter().rposition(|l| l.role == Role::User);
        if self.lines[self.answer_start..]
            .iter()
            .any(|l| l.role == Role::Tool)
        {
            if let Some(at) = user.filter(|at| *at + 1 == self.answer_start) {
                let question = self.lines[at].text.clone();
                self.restore_question(question);
                self.lines.truncate(at);
            } else {
                // Resume from tool results already in the chat keeps those results.
                self.lines.truncate(self.answer_start);
            }
            return;
        }
        let empty_answer = self
            .lines
            .last()
            .is_some_and(|l| l.role == Role::Assistant && l.text.is_empty());
        if !empty_answer {
            return;
        }
        self.lines.pop();
        if self.lines.last().is_some_and(|l| l.role == Role::User)
            && let Some(question) = self.lines.pop()
        {
            self.restore_question(question.text);
        }
    }

    /// Puts an unanswered question back into the input box, in front of anything typed
    /// since (the input box stays editable while an answer streams).
    pub(crate) fn restore_question(&mut self, question: String) {
        self.input = if self.input.trim().is_empty() {
            question
        } else {
            format!("{question}\n{}", self.input)
        };
    }
}

#[cfg(test)]
#[path = "replies_tests.rs"]
mod tests;
