//! Scripted tool calls (task 6.2), shaped like b12069's output recorded in task 6.1
//! (`docs/ENVIRONMENT.md`, "Tool calling").
//!
//! Only when the request has `tools`. The last user message is the script: each line
//! `CALL <tool> <json args>` is one round of tool calls (several calls in one round are
//! separated by ` ;; `). Round N is answered once the conversation holds N-1 assistant
//! tool-call messages after that user message. `LOOP <tool> <json args>` calls the tool in
//! every round (round-limit tests). When the script is used up and the last message is a
//! `tool` message, the reply is text quoting the tool results: `Tool result: <a> | <b>`.

use serde_json::{Value, json};

pub struct Call {
    pub id: String,
    pub name: String,
    /// Sent exactly as written in the script, so tests can send malformed JSON.
    pub arguments: String,
}

pub enum ToolReply {
    Calls(Vec<Call>),
    Text(String),
}

/// `None` when the request is not a scripted tool conversation.
pub fn reply(body: &Value) -> Option<ToolReply> {
    body.get("tools")?;
    let messages = body.get("messages")?.as_array()?;
    let user_at = messages.iter().rposition(|m| m["role"] == "user")?;
    let script = messages[user_at]["content"].as_str()?;
    let rounds_done = messages[user_at..]
        .iter()
        .filter(|m| m["role"] == "assistant" && m.get("tool_calls").is_some())
        .count();
    let mut rounds = Vec::new();
    for line in script.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("LOOP ") {
            return Some(ToolReply::Calls(parse_round(rest, rounds_done)));
        }
        if let Some(rest) = line.strip_prefix("CALL ") {
            rounds.push(rest);
        }
    }
    if let Some(round) = rounds.get(rounds_done) {
        return Some(ToolReply::Calls(parse_round(round, rounds_done)));
    }
    if messages.last()?["role"] != "tool" {
        return None;
    }
    let after_call = messages
        .iter()
        .rposition(|m| m["role"] == "assistant")
        .map_or(0, |i| i + 1);
    let results: Vec<&str> = messages[after_call..]
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect();
    Some(ToolReply::Text(format!(
        "Tool result: {}",
        results.join(" | ")
    )))
}

/// `echo {"text":"hi"} ;; add {"a":1,"b":2}` -> two calls.
fn parse_round(round: &str, round_index: usize) -> Vec<Call> {
    round
        .split(" ;; ")
        .enumerate()
        .map(|(i, call)| {
            let (name, arguments) = call.trim().split_once(' ').unwrap_or((call.trim(), "{}"));
            Call {
                id: format!("call_{round_index}_{i}"),
                name: name.to_owned(),
                arguments: arguments.trim().to_owned(),
            }
        })
        .collect()
}

/// `message.tool_calls` of a non-streamed reply.
pub fn calls_json(calls: &[Call]) -> Value {
    calls
        .iter()
        .map(|call| {
            json!({"type": "function",
                   "function": {"name": call.name, "arguments": call.arguments},
                   "id": call.id})
        })
        .collect()
}

/// Streamed `delta`s: the first one of each call has id, type, name and the first piece
/// of the arguments; later ones only `index` and 3-character argument pieces, split
/// anywhere like the real engine.
pub fn call_deltas(calls: &[Call]) -> Vec<Value> {
    let mut deltas = Vec::new();
    for (index, call) in calls.iter().enumerate() {
        let chars: Vec<char> = call.arguments.chars().collect();
        let mut pieces = chars.chunks(3).map(|c| c.iter().collect::<String>());
        let first = pieces.next().unwrap_or_default();
        deltas.push(
            json!({"tool_calls": [{"index": index, "id": call.id, "type": "function",
                                          "function": {"name": call.name, "arguments": first}}]}),
        );
        for piece in pieces {
            deltas.push(json!({"tool_calls": [{"index": index,
                                              "function": {"arguments": piece}}]}));
        }
    }
    deltas
}
