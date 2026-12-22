//! Keeps a long tool-calling turn inside the model's context. Nothing is touched until it
//! is 90% full. Then the older part is replaced by the model's own summary, the newest
//! messages stay word for word, and the work carries on.

use serde_json::Value;
use slimllm_core::chat::{ChatClient, ChatRequest, WireMessage};

/// The context is compacted from this fill level (percent).
pub const COMPACT_AT: u64 = 90;
/// Share of the context that the newest messages may keep, word for word (percent).
const KEEP_RECENT: u64 = 30;
/// Characters per token for text the engine has not counted yet; low, so it errs towards
/// "full".
const CHARS_PER_TOKEN: u64 = 3;
/// Longest tool result or call in the text that gets summarized, in characters.
const SUMMARIZED_CHARS: usize = 2_000;
/// Room for the summary, including any thinking the model does first.
const SUMMARY_TOKENS: u64 = 4_000;
const SUMMARIZE: &str = "You compress an assistant's unfinished work. Write a factual summary \
    of the conversation below so the work can continue from the summary alone: what the user \
    asked for and their preferences, what was done (exact file paths, commands, results), \
    what was learned, current state, and the next steps. Keep names, numbers and paths \
    exact. Do not continue the work.";
const CARRY_ON: &str = "Continue the work now, using your tools. Do not stop to report on \
    this summary and do not repeat finished steps.";

fn characters(message: &WireMessage) -> usize {
    let calls: usize = message
        .tool_calls
        .iter()
        .map(|c| c.function.name.len() + c.function.arguments.len())
        .sum();
    message.content.chars().count() + calls
}

/// Roughly how many tokens these messages are.
#[must_use]
pub fn estimate_messages(messages: &[WireMessage]) -> u64 {
    messages.iter().map(|m| characters(m) as u64).sum::<u64>() / CHARS_PER_TOKEN
}

/// Roughly how many tokens the whole request is, tool definitions included.
#[must_use]
pub fn estimate_tokens(request: &ChatRequest) -> u64 {
    let tools = request
        .params
        .get("tools")
        .map_or(0, |tools: &Value| tools.to_string().len());
    estimate_messages(&request.messages) + tools as u64 / CHARS_PER_TOKEN
}

/// Where the part kept word for word starts: as many of the newest messages as fit in
/// `budget` tokens, never starting with a tool result (it needs its call), and always
/// leaving some of the model's work to summarize. `None` = nothing worth summarizing.
fn split(messages: &[WireMessage], budget: u64) -> Option<usize> {
    let first = usize::from(messages.first().is_some_and(|m| m.role == "system"));
    let worked = |at: usize| messages[first..at].iter().any(|m| m.role == "assistant");
    let starts: Vec<usize> = (first..messages.len())
        .filter(|&at| messages[at].role != "tool" && worked(at))
        .collect();
    starts
        .iter()
        .copied()
        .find(|&at| estimate_messages(&messages[at..]) <= budget)
        // Even the newest group is too big: summarize everything.
        .or_else(|| worked(messages.len()).then_some(messages.len()))
}

/// The conversation as plain text for summarizing; the oldest part is dropped beyond
/// `budget` characters.
fn transcript(messages: &[WireMessage], budget: usize) -> String {
    let mut text = String::new();
    for message in messages.iter().filter(|m| m.role != "system") {
        let content: String = if message.role == "tool" {
            message.content.chars().take(SUMMARIZED_CHARS).collect()
        } else {
            message.content.clone()
        };
        text.push_str(&format!("{}: {content}\n", message.role));
        for call in &message.tool_calls {
            let arguments: String = call
                .function
                .arguments
                .chars()
                .take(SUMMARIZED_CHARS)
                .collect();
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

/// The new conversation: the system prompt, the summary (with the latest request, if that
/// is no longer among the kept messages), then the kept messages.
fn rebuilt(messages: &[WireMessage], from: usize, summary: &str) -> Vec<WireMessage> {
    let system = messages.first().filter(|m| m.role == "system").cloned();
    let (older, recent) = messages.split_at(from);
    let asked = if recent.iter().any(|m| m.role == "user") {
        ""
    } else {
        older
            .iter()
            .rev()
            .find(|m| m.role == "user")
            // An earlier compaction's note: keep only the request in front of it.
            .map_or("", |m| {
                m.content.split(NOTE).next().unwrap_or_default().trim_end()
            })
    };
    let note = format!("{asked}\n\n{NOTE}\n{}\n\n{CARRY_ON}]", summary.trim());
    let mut new: Vec<WireMessage> = system.into_iter().collect();
    new.push(WireMessage::new("user", note.trim_start()));
    // Two user messages in a row are refused by some chat templates.
    if recent.first().is_some_and(|m| m.role == "user") {
        new.push(WireMessage::new("assistant", "Understood. Continuing."));
    }
    new.extend_from_slice(recent);
    new
}

const NOTE: &str = "[The earlier part of this work was summarized to free context:";

/// Compacts `request` for a context of `size` tokens. `false` when there was nothing to
/// summarize or the model gave no summary: the request is then unchanged.
pub async fn compact(
    client: &ChatClient,
    request: &mut ChatRequest,
    size: u64,
) -> slimllm_core::Result<bool> {
    let budget = size.saturating_mul(KEEP_RECENT) / 100;
    let Some(from) = split(&request.messages, budget) else {
        return Ok(false);
    };
    // About two thirds of the context in text, leaving room for the summary.
    let room = usize::try_from(size.saturating_mul(2)).unwrap_or(usize::MAX);
    let mut params = serde_json::Map::new();
    params.insert("max_tokens".into(), SUMMARY_TOKENS.into());
    let summary = client
        .complete(&ChatRequest {
            model: request.model.clone(),
            messages: vec![
                WireMessage::new("system", SUMMARIZE),
                WireMessage::new("user", transcript(&request.messages[..from], room)),
            ],
            params,
        })
        .await?
        .text;
    if summary.trim().is_empty() {
        return Ok(false);
    }
    request.messages = rebuilt(&request.messages, from, &summary);
    Ok(true)
}

#[cfg(test)]
#[path = "context_fit_tests.rs"]
mod tests;
