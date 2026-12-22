//! What a follow-up in a picture chat remembers. The last finished picture goes to the engine
//! and carries the memory; the prompts that led to it are kept with the turn.

use crate::store_types::{Conversation, Input};

/// At most this many earlier prompts are sent along.
pub const MAX_PROMPTS: usize = 6;
/// At most about this many characters of earlier prompts are sent along.
pub const MAX_CHARS: usize = 1500;
/// Whether those prompts are also written into the text the engine gets. Off: the picture
/// model draws whatever the text names, so an old "red apple" turned a green apple red again
/// two messages later, however the list was worded (measured in 19.84). The user decides.
pub const SEND_EARLIER_PROMPTS: bool = false;

/// The prompts behind the picture of turn `base`, oldest first: its own, then the prompts of
/// the pictures it was changed from. A plain new picture (the first one, or "start from
/// scratch") ends the story. Retries and other branches of the chat are not part of it.
#[must_use]
pub fn story(conversation: &Conversation, base: &str) -> Vec<String> {
    let mut prompts = Vec::new();
    let mut next = Some(base);
    let mut used = 0;
    while let Some(id) = next {
        if prompts.len() >= MAX_PROMPTS {
            break;
        }
        let Some(turn) = conversation.turns.iter().find(|t| t.id == id) else {
            break;
        };
        let line = one_line(&turn.prompt);
        let length = line.chars().count();
        if used + length > MAX_CHARS {
            // The newest prompt is always kept, cut short if it alone is too long.
            if prompts.is_empty() {
                prompts.push(line.chars().take(MAX_CHARS).collect());
            }
            break;
        }
        used += length;
        prompts.push(line);
        next = turn.inputs.iter().find_map(|input| match input {
            // Inputs only point back; anything else would loop.
            Input::Turn { turn: from } if from.as_str() < id => Some(from.as_str()),
            _ => None,
        });
    }
    prompts.reverse();
    prompts
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text the engine gets for `prompt`.
#[must_use]
pub fn message(memory: &[String], prompt: &str) -> String {
    if SEND_EARLIER_PROMPTS {
        with_earlier(memory, prompt)
    } else {
        prompt.to_string()
    }
}

/// `prompt`, then the earlier prompts. The new request goes first: with the old words in
/// front, the model did not even make the first change.
#[must_use]
pub fn with_earlier(memory: &[String], prompt: &str) -> String {
    if memory.is_empty() {
        return prompt.to_string();
    }
    let mut text = format!("{prompt}\n\nEarlier in this chat:");
    for earlier in memory {
        text.push_str("\n- ");
        text.push_str(earlier);
    }
    text
}
