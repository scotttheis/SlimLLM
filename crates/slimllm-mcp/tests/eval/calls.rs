//! Calling tools for 14.2 (the project plan Phase 14): every call has a time limit (no hang) and no
//! reply may contain the planted secrets (`server::SECRETS`); the case table's examples are
//! filled in (`{tmp}`, `{model}`, a fresh `{chat_id}`) and results checked against `expect`.

use std::time::Duration;

use rmcp::model::{CallToolRequestParams, CallToolResult};
use serde_json::{Value, json};

use super::cases::{Area, Case, cases};
use super::server::{EvalServer, Options, SECRETS, Switches};

/// No single call may take longer than this.
pub const LIMIT: Duration = Duration::from_secs(30);

/// A reply: a tool result, or a protocol error (bad parameters are refused before the tool runs).
pub enum Reply {
    Tool(CallToolResult),
    Refused(String),
}

impl Reply {
    pub fn text(&self) -> String {
        match self {
            Self::Refused(error) => error.clone(),
            Self::Tool(result) => {
                let mut text: Vec<String> = result
                    .content
                    .iter()
                    .filter_map(|c| c.as_text().map(|t| t.text.clone()))
                    .collect();
                if let Some(value) = &result.structured_content {
                    text.push(value.to_string());
                }
                text.join("\n")
            }
        }
    }

    pub fn failed(&self) -> bool {
        match self {
            Self::Refused(_) => true,
            Self::Tool(result) => result.is_error == Some(true),
        }
    }

    /// The structured result, or `null`. A legacy peer gets a list only as text:
    /// `structuredContent` must be an object there.
    pub fn data(&self) -> Value {
        match self {
            Self::Tool(result) => result.structured_content.clone().unwrap_or_else(|| {
                let text = result.content.first().and_then(|c| c.as_text());
                text.and_then(|t| serde_json::from_str(&t.text).ok())
                    .filter(Value::is_array)
                    .unwrap_or(Value::Null)
            }),
            Self::Refused(_) => Value::Null,
        }
    }
}

pub fn request(tool: &str, args: Value) -> CallToolRequestParams {
    let mut request = CallToolRequestParams::new(tool.to_owned());
    if let Value::Object(args) = args {
        request = request.with_arguments(args);
    }
    request
}

pub async fn call(server: &EvalServer, tool: &str, args: Value) -> Reply {
    let request = request(tool, args);
    let reply = match tokio::time::timeout(LIMIT, server.client.call_tool(request)).await {
        Ok(Ok(result)) => Reply::Tool(result),
        Ok(Err(error)) => Reply::Refused(error.to_string()),
        Err(_) => panic!("{tool} did not answer within {LIMIT:?}"),
    };
    let text = reply.text();
    for secret in SECRETS {
        assert!(!text.contains(secret), "{tool} returned a secret: {text}");
    }
    reply
}

/// The example input with `{tmp}` (the server's temporary folder) and `{model}` (a model the
/// mock engine lists) filled in, plus any `extra` placeholders.
pub fn example_with(case: &Case, server: &EvalServer, extra: &[(&str, &str)]) -> Value {
    let tmp = server._tmp.path().display().to_string().replace('\\', "/");
    let mut text = case
        .example
        .replace("{tmp}", &tmp)
        .replace("{model}", mock_engine::MOCK_MODEL_2_ID);
    for (name, value) in extra {
        text = text.replace(name, value);
    }
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{}: example is not JSON: {e}", case.tool))
}

pub fn example(case: &Case, server: &EvalServer) -> Value {
    example_with(case, server, &[])
}

pub async fn still_answers(server: &EvalServer) {
    let listed = tokio::time::timeout(LIMIT, server.client.list_all_tools()).await;
    assert!(
        matches!(listed, Ok(Ok(ref tools)) if !tools.is_empty()),
        "the server stopped answering"
    );
}

pub fn everything(engine: bool) -> Options {
    Options {
        switches: Switches::everything(),
        engine,
    }
}

pub fn part(area: Area) -> Vec<Case> {
    cases().into_iter().filter(|c| c.area == area).collect()
}

/// A saved chat with one question and its answer, so every `{chat_id}` tool has something to
/// work on. A fresh one per case: `delete_saved_chat` and `remove_saved_chat_turn` sit in the
/// middle of the table.
pub async fn seed_chat(server: &EvalServer) -> String {
    let chat = json!({"chat": {"format_version": 1, "title": "Seed", "messages": [
        {"role": "user", "content": "Hi there", "time": "2026-12-01T10:00:00Z"},
        {"role": "assistant", "content": "Hello.", "time": "2026-12-01T10:00:01Z"}
    ]}});
    let reply = call(server, "save_saved_chat", chat).await;
    assert!(!reply.failed(), "seeding a chat failed: {}", reply.text());
    reply.data()["id"].as_str().unwrap().to_owned()
}

/// Calls each tool of `area` with its example; returns every mismatch with the case table.
pub async fn good_input(server: &EvalServer, area: Area) -> Vec<String> {
    let mut problems = Vec::new();
    for case in part(area) {
        let chat_id = if case.example.contains("{chat_id}") {
            seed_chat(server).await
        } else {
            String::new()
        };
        let args = example_with(&case, server, &[("{chat_id}", &chat_id)]);
        let reply = call(server, case.tool, args).await;
        let text = reply.text();
        let short: String = text.chars().take(300).collect();
        match case.mock_error {
            Some(expected) if !(reply.failed() && text.contains(expected)) => {
                problems.push(format!(
                    "{}: expected an error with {expected:?}, got: {short}",
                    case.tool
                ))
            }
            Some(_) => {}
            None if reply.failed() => problems.push(format!("{}: failed: {short}", case.tool)),
            None => {
                for want in case.expect {
                    if !text.contains(want) {
                        problems.push(format!("{}: no {want:?} in: {short}", case.tool));
                    }
                }
            }
        }
    }
    problems
}
