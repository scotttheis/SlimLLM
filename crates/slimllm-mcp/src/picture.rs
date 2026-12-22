//! The chat's built-in picture tool (PHASE21_DESIGN.md 21B) and the prompt writer. The tool
//! only proposes a prompt: the tool loop ends the turn with it and nothing is drawn until
//! the person says yes.

use std::sync::Arc;

use rmcp::model::Tool;
use serde_json::{Value, json};
use slimllm_core::chat::{ChatClient, ChatRequest, WireMessage};

pub const TOOL: &str = "picture__draw";

/// What the chat model reads about the tool.
pub const DESCRIPTION: &str = "Propose a picture for SlimLLM to draw. Call this when the \
    person asks for a picture, image, drawing, photo or illustration. Write one detailed \
    English prompt for the picture model: subject, setting, style, lighting, colours, \
    composition; put any words that must appear in the picture in quotes; at most 800 \
    characters. The person sees the prompt and must approve it; nothing is drawn yet. After \
    calling it, stop and wait.";

/// The tool result of an accepted call.
pub const RESULT_TEXT: &str = "Shown to the person for approval. Wait for their answer.";

/// Longest prompt, in characters.
const MAX_CHARS: usize = 800;

const WRITER: &str = "Turn the person's request into one prompt for a picture model. Write \
    one detailed English prompt: subject, setting, style, lighting, colours, composition; \
    put any words that must appear in the picture in quotes; at most 800 characters. \
    Answer with the prompt only: no introduction, no explanation.";

/// The tool as the model sees it.
#[must_use]
pub fn tool() -> (String, Tool) {
    let Value::Object(schema) = json!({"type": "object", "properties": {
        "prompt": {"type": "string", "description": "The prompt for the picture model"}
    }, "required": ["prompt"]}) else {
        unreachable!("the schema is an object")
    };
    let tool = Tool::new(TOOL, DESCRIPTION, Arc::new(schema));
    (TOOL.to_owned(), tool)
}

/// The prompt trimmed, without surrounding quotes and at most 800 characters; `None` when
/// nothing is left.
#[must_use]
pub fn clean(prompt: &str) -> Option<String> {
    let cut: String = unquoted(prompt.trim()).chars().take(MAX_CHARS).collect();
    let cut = cut.trim();
    (!cut.is_empty()).then(|| cut.to_owned())
}

/// Removes quotes around the whole text. Quoted words at both ends (`"OPEN" next to
/// "SHUT"`) are not surrounding quotes and stay.
fn unquoted(text: &str) -> &str {
    for (open, close) in [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')] {
        let Some(inner) = text
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close))
        else {
            continue;
        };
        let mut before = ' ';
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            let apostrophe =
                before.is_alphanumeric() && chars.peek().is_some_and(|n| n.is_alphanumeric());
            if (c == open || c == close) && !apostrophe {
                // The first inner quote must open a quoted part, not close the first one.
                let opens = c == open && (open != close || !before.is_alphanumeric());
                return if opens { inner.trim() } else { text };
            }
            before = c;
        }
        return inner.trim();
    }
    text
}

/// Asks `model` (without tools) to turn `request` into a picture prompt. On any error, or
/// an empty answer, the person's own words are returned.
pub async fn write_prompt(client: &ChatClient, model: &str, request: &str) -> String {
    let chat = ChatRequest {
        model: Some(model.to_owned()),
        messages: vec![
            WireMessage::new("system", WRITER),
            WireMessage::new("user", request),
        ],
        ..ChatRequest::default()
    };
    match client.complete(&chat).await {
        Ok(answer) => clean(&answer.text).unwrap_or_else(|| request.to_owned()),
        Err(_) => request.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_are_cleaned() {
        assert_eq!(clean("  \"a fox\" ").as_deref(), Some("a fox"));
        assert_eq!(clean("“a fox's den”").as_deref(), Some("a fox's den"));
        assert_eq!(
            clean("\"a sign saying \"Hi\"\"").as_deref(),
            Some("a sign saying \"Hi\"")
        );
        let two = "\"OPEN\" next to \"SHUT\"";
        assert_eq!(clean(two).as_deref(), Some(two));
        assert_eq!(clean(" \"  \" "), None);
        assert_eq!(clean(""), None);
        assert_eq!(clean(&"é".repeat(900)).unwrap().chars().count(), 800);
    }
}
