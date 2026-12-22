//! "Compact": the model sums a long chat up and a new chat continues from the summary. The
//! desktop app's button and the MCP tool `compact_saved_chat` share the wording.

use crate::chat::WireMessage;

/// Longest tool result kept in the text that gets summarized, in characters.
const TOOL_CHARS: usize = 600;
/// Context size assumed for the summary when the engine has not told us.
pub const ASSUMED_CONTEXT: u64 = 32_768;
/// Longest summary asked for.
pub const SUMMARY_TOKENS: u64 = 4_000;

const SUMMARIZE: &str = "You compress conversations. Write a short, factual summary of the \
    conversation below so work can continue from the summary alone: what the user asked \
    for and their preferences, what was done (exact file paths, commands, results), \
    current state, and what is still open. Do not continue the conversation.";

/// What the model answers in the new chat, after being given the summary.
pub const UNDERSTOOD: &str = "Understood. I will continue from there.";

/// The first message of the new chat.
#[must_use]
pub fn summary_message(summary: &str) -> String {
    format!("Summary of our conversation so far:\n{}", summary.trim())
}

/// What is sent to the model for a chat in a context of `size` tokens.
#[must_use]
pub fn request_messages(history: &[WireMessage], size: u64) -> Vec<WireMessage> {
    // About half the context in characters leaves ample room for the answer.
    let budget = usize::try_from(size.saturating_mul(2)).unwrap_or(usize::MAX);
    vec![
        WireMessage::new("system", SUMMARIZE),
        WireMessage::new("user", transcript(history, budget)),
    ]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_leaves_the_system_prompt_out_and_keeps_the_newest_part() {
        let history = [
            WireMessage::new("system", "secret rules"),
            WireMessage::new("user", "old ".repeat(100)),
            WireMessage::new("assistant", "the newest answer"),
        ];
        let messages = request_messages(&history, 40);
        assert_eq!(messages.len(), 2);
        assert!(!messages[1].content.contains("secret"));
        assert!(messages[1].content.contains("the newest answer"));
        assert!(messages[1].content.len() < 200);
    }
}
