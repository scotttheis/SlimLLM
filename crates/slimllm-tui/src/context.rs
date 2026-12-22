//! Context length: the figure in the status bar, `/context`, and `/compact`, which
//! replaces the conversation with the model's own short summary of it.

use std::sync::Arc;

use slimllm_core::chat::{ChatClient, ChatRequest, StreamEvent, WireMessage, auto_model};
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::RouterClient;
use slimllm_mcp::computer::ComputerTools;
use slimllm_mcp::toolloop::openai_tools;

use crate::app::{Action, App, Reply, Role};
use crate::full_access::FullAccess;
use crate::mcp_tasks::ReplySender;

/// Longest tool result kept in the text that gets summarized, in characters.
const TOOL_CHARS: usize = 600;
/// Context size assumed before the engine has told us.
const ASSUMED_CONTEXT: u64 = 32_768;
const SUMMARY_TOKENS: u64 = 4_000;
/// Without tools, a new message compacts the chat first once the context is this full
/// (percent).
const AUTO_COMPACT_PERCENT: u64 = slimllm_mcp::context_fit::COMPACT_AT;

/// The engine's token count, valid for the chat and model it was made with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Counted {
    chat: String,
    model: Option<String>,
    tokens: u64,
}

const SUMMARIZE: &str = "You compress conversations. Write a short, factual summary of the \
    conversation below so work can continue from the summary alone: what the user asked \
    for and their preferences, what was done (exact file paths, commands, results), \
    current state, and what is still open. Do not continue the conversation.";

/// Used and total tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextUse {
    pub used: u64,
    pub size: u64,
}

impl ContextUse {
    fn percent(self) -> u64 {
        self.used * 100 / self.size.max(1)
    }

    /// For the status bar, e.g. `ctx 7.9k/32.8k (24%)`.
    pub(crate) fn short(self) -> String {
        let k = |n: u64| format!("{:.1}k", n as f64 / 1000.0);
        format!(
            "ctx {}/{} ({}%)",
            k(self.used),
            k(self.size),
            self.percent()
        )
    }

    fn long(self) -> String {
        format!(
            "Context: about {} of {} tokens used ({}%). /compact shortens it, /clear \
             empties it.",
            self.used,
            self.size,
            self.percent()
        )
    }
}

impl App {
    /// `/compact`.
    pub(crate) fn start_compact(&mut self) -> Action {
        if !self.lines.iter().any(|l| l.role == Role::Assistant) {
            self.push(Role::Info, "There is nothing to compact yet.");
            return Action::None;
        }
        let size = self.context.map_or(ASSUMED_CONTEXT, |c| c.size);
        // About half the context in characters leaves ample room for the answer.
        let budget = usize::try_from(size.saturating_mul(2)).unwrap_or(usize::MAX);
        let transcript = transcript(&self.history(), budget);
        self.push(Role::Info, "Compacting the context... Esc cancels.");
        self.next_id += 1;
        self.streaming = Some(self.next_id);
        let mut params = serde_json::Map::new();
        params.insert("max_tokens".into(), SUMMARY_TOKENS.into());
        Action::Compact {
            id: self.next_id,
            request: ChatRequest {
                model: self.settings.model.clone(),
                messages: vec![
                    WireMessage::new("system", SUMMARIZE),
                    WireMessage::new("user", transcript),
                ],
                params,
            },
        }
    }

    pub(crate) fn should_auto_compact(&self) -> bool {
        self.context
            .is_some_and(|c| c.percent() >= AUTO_COMPACT_PERCENT)
            && self.lines.iter().any(|l| l.role == Role::Assistant)
    }

    /// Compacts now and keeps `message` to send afterwards.
    pub(crate) fn compact_then_send(&mut self, message: String) -> Action {
        self.push(
            Role::Info,
            "The context is nearly full: shortening it first, then sending your message.",
        );
        self.pending = Some(message);
        self.start_compact()
    }

    /// After a reply: sends the message that waited for an automatic compaction.
    pub(crate) fn follow_up(&mut self) -> Action {
        if self.streaming.is_some() {
            return Action::None;
        }
        // `context` is cleared once the summary has replaced the chat.
        if self.context.is_none()
            && let Some(mut message) = self.pending.take()
        {
            // A note typed while compaction was running belongs with the message that
            // triggered it: neither one has been sent to the model yet.
            for queued in self.after_reply.drain(..) {
                if !message.is_empty() {
                    message.push_str("\n\n");
                }
                message.push_str(&queued);
            }
            return self.submit_with_draft(message);
        }
        if let Some(message) = self.after_reply.pop_front() {
            return self.submit_with_draft(message);
        }
        Action::None
    }

    fn submit_with_draft(&mut self, message: String) -> Action {
        // Whatever was typed meanwhile stays in the box.
        let draft = std::mem::replace(&mut self.input, message);
        let action = self.submit();
        self.cursor = draft.chars().count();
        self.input = draft;
        action
    }

    /// The summary arrived: it becomes the whole of a new chat (the old one stays saved).
    pub(crate) fn finish_compact(&mut self, result: Result<String, String>) {
        self.streaming = None;
        match result {
            Ok(summary) if !summary.trim().is_empty() => {
                let system = self.chat.system_prompt.clone();
                self.start_new_chat();
                self.chat.system_prompt = system;
                self.lines.clear();
                self.push(
                    Role::Info,
                    "Context compacted. The full chat is still in /chats.",
                );
                self.push(
                    Role::User,
                    format!("Summary of our conversation so far:\n{}", summary.trim()),
                );
                self.push(Role::Assistant, "Understood. I will continue from there.");
                self.dirty = true;
                // The old figure no longer applies; the status bar measures again.
                self.context = None;
            }
            Ok(_) => {
                self.push(
                    Role::Info,
                    "The model returned no summary; nothing was changed.",
                );
                self.restore_compact_input();
            }
            Err(error) => {
                self.push(Role::Info, format!("Could not compact: {error}"));
                self.restore_compact_input();
            }
        }
    }

    /// Compaction failed, so return the waiting message, queued notes and current draft
    /// together in the order the user entered them.
    fn restore_compact_input(&mut self) {
        let mut restored = Vec::new();
        if let Some(message) = self.pending.take() {
            restored.push(message);
        }
        restored.extend(self.pending_interjections.drain(..));
        restored.extend(self.after_reply.drain(..));
        if !self.input.is_empty() {
            restored.push(std::mem::take(&mut self.input));
        }
        self.input = restored.join("\n\n");
        self.cursor = self.input_len();
        self.anchor = None;
        self.chat_selection = None;
    }

    /// The engine counted the context while answering: shown at once.
    pub(crate) fn on_tokens(&mut self, tokens: u64) {
        self.counted = Some(Counted {
            chat: self.chat.id.clone(),
            model: self.settings.model.clone(),
            tokens,
        });
        if let Some(context) = self.context.as_mut() {
            context.used = tokens;
        }
    }

    /// The engine's count, if it belongs to the open chat and model.
    pub(crate) fn counted_here(&self) -> Option<u64> {
        self.counted
            .as_ref()
            .filter(|c| c.chat == self.chat.id && c.model == self.settings.model)
            .map(|c| c.tokens)
    }

    pub(crate) fn on_context(&mut self, measured: Result<ContextUse, String>, show: bool) {
        match measured {
            Ok(mut context) => {
                // Counting the text misses formatting and tool definitions.
                context.used = self.counted_here().unwrap_or(context.used);
                self.context = Some(context);
                if show {
                    self.push(Role::Info, context.long());
                }
            }
            Err(error) if show => {
                self.push(
                    Role::Info,
                    format!("Could not measure the context: {error}"),
                );
            }
            Err(_) => {}
        }
    }

    /// Changes whenever the status bar's figure is out of date.
    pub(crate) fn context_stamp(&self) -> (usize, bool, Option<String>) {
        (
            self.lines.len(),
            self.streaming.is_some(),
            self.settings.model.clone(),
        )
    }
}

/// The conversation as plain text, tool results cut short; the oldest part is dropped
/// when it is still longer than `budget` characters.
fn transcript(messages: &[WireMessage], budget: usize) -> String {
    let mut text = String::new();
    for message in messages.iter().filter(|m| m.role != "system") {
        let mut content = message.content.clone();
        if message.role == "tool"
            && let Some((end, _)) = content.char_indices().nth(TOOL_CHARS)
        {
            content.truncate(end);
            content.push_str(" [cut]");
        }
        text.push_str(&format!("{}: {content}\n", message.role));
        for call in &message.tool_calls {
            let arguments: String = call.function.arguments.chars().take(TOOL_CHARS).collect();
            text.push_str(&format!("called {} {arguments}\n", call.function.name));
        }
    }
    let excess = text.chars().count().saturating_sub(budget);
    if excess > 0 {
        let from = text.char_indices().nth(excess).map_or(0, |(i, _)| i);
        text = format!("[earlier part left out]\n{}", &text[from..]);
    }
    text
}

/// Sends the summary request and reports the whole answer.
pub(crate) async fn summarize(
    client: Arc<ChatClient>,
    settings: ClientSettings,
    id: u64,
    mut request: ChatRequest,
    tx: ReplySender,
) {
    let result = async {
        if request.model.is_none() {
            request.model = Some(auto_model(&settings).await?);
        }
        let mut stream = client.stream(&request).await?;
        let mut summary = String::new();
        while let Some(event) = stream.next().await {
            if let StreamEvent::Content(piece) = event? {
                summary.push_str(&piece);
            }
        }
        Ok::<_, slimllm_core::Error>(summary)
    }
    .await;
    let _ = tx.send((id, Reply::Compacted(result.map_err(|e| e.to_string()))));
}

/// Counts the conversation's tokens. With `show` (`/context`) the answer is also written
/// in the chat; without it, a model that is not loaded is left alone.
pub(crate) fn measure(
    router: Arc<RouterClient>,
    settings: ClientSettings,
    full: Option<&FullAccess>,
    mut messages: Vec<WireMessage>,
    show: bool,
    tx: ReplySender,
) {
    let mut text = String::new();
    if let Some(full) = full {
        full.prepend(&mut messages);
        text.push_str(&openai_tools(&ComputerTools::tools()).to_string());
    }
    for message in &messages {
        text.push('\n');
        text.push_str(&message.content);
        for call in &message.tool_calls {
            text.push_str(&call.function.arguments);
        }
    }
    tokio::spawn(async move {
        let result = async {
            let model = match settings.model.clone() {
                Some(model) => model,
                None => auto_model(&settings).await?,
            };
            if !show {
                let loaded = router
                    .models()
                    .await?
                    .iter()
                    .any(|m| m.id == model && m.status.as_deref() == Some("loaded"));
                if !loaded {
                    return Err(slimllm_core::Error::Message("not loaded".into()));
                }
            }
            let size = router.context_size(&model).await?;
            let used = router.count_tokens(&model, &text).await?;
            Ok::<_, slimllm_core::Error>(ContextUse { used, size })
        }
        .await;
        let result = result.map_err(|error| error.to_string());
        let _ = tx.send((0, Reply::Context(result, show)));
    });
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;
