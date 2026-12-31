//! One engine turn and the shapes the tool loop reads and writes.

use super::*;
use tokio::sync::mpsc::UnboundedReceiver;

/// Part of llama-server's answer to a request that does not fit.
/// The model's context size from the engine, if it can say.
pub(super) async fn measure(
    router: Option<&RouterClient>,
    request: &ChatRequest,
) -> Option<Window> {
    let model = request.model.as_deref()?;
    let size = router?.context_size(model).await.ok()?;
    Some(Window { size, used: None })
}

/// The engine's count plus an estimate for what was added since; without a count, an
/// estimate of the whole request. Never full while the size is unknown.
pub(super) fn nearly_full(
    window: Option<Window>,
    request: &ChatRequest,
    counted: Option<Counted>,
) -> bool {
    let Some(window) = window else {
        return false;
    };
    let used = match counted {
        Some(c) => {
            let added = request.messages.get(c.messages..).unwrap_or_default();
            c.tokens + context_fit::estimate_messages(added)
        }
        None => context_fit::estimate_tokens(request),
    };
    used.saturating_mul(100) / window.size.max(1) >= context_fit::COMPACT_AT
}

pub(super) const TOO_LONG: &str = "exceeds the available context size";

pub(super) fn without_system(messages: &[WireMessage]) -> Vec<WireMessage> {
    messages
        .iter()
        .filter(|m| m.role != "system")
        .cloned()
        .collect()
}

/// One streamed model turn: its text, its tool calls (joined by `index`), and the finish.
pub(super) async fn stream_turn(
    client: &ChatClient,
    request: &ChatRequest,
    events: &mut (impl FnMut(LoopEvent) + Send),
) -> slimllm_core::Result<(String, Vec<ToolCall>, Finish)> {
    let (text, calls, finish, _) = stream_turn_inner(client, request, events, None).await?;
    Ok((text, calls, finish))
}

/// A streamed model turn that can pause when the user adds information.
pub(super) async fn stream_turn_interruptible(
    client: &ChatClient,
    request: &ChatRequest,
    events: &mut (impl FnMut(LoopEvent) + Send),
    interjections: &mut UnboundedReceiver<String>,
) -> slimllm_core::Result<(String, Vec<ToolCall>, Finish, Option<String>)> {
    stream_turn_inner(client, request, events, Some(interjections)).await
}

async fn stream_turn_inner(
    client: &ChatClient,
    request: &ChatRequest,
    events: &mut (impl FnMut(LoopEvent) + Send),
    mut interjections: Option<&mut UnboundedReceiver<String>>,
) -> slimllm_core::Result<(String, Vec<ToolCall>, Finish, Option<String>)> {
    let mut stream = client.stream(request).await?;
    let mut text = String::new();
    let mut calls: Vec<ToolCall> = Vec::new();
    let mut finish = Finish::default();
    let mut receive_interjections = true;

    enum Next {
        Message(Option<String>),
        Event(Option<slimllm_core::Result<StreamEvent>>),
    }

    loop {
        let next = match interjections.as_deref_mut() {
            Some(receiver) if receive_interjections => {
                tokio::select! {
                    biased;
                    message = receiver.recv() => Next::Message(message),
                    event = stream.next() => Next::Event(event),
                }
            }
            _ => Next::Event(stream.next().await),
        };
        let event = match next {
            Next::Message(Some(message)) => {
                return Ok((text, calls, finish, Some(message)));
            }
            Next::Message(None) => {
                receive_interjections = false;
                continue;
            }
            Next::Event(Some(event)) => event?,
            Next::Event(None) => break,
        };
        match event {
            StreamEvent::Content(piece) => {
                text.push_str(&piece);
                events(LoopEvent::Content(piece));
            }
            StreamEvent::ToolCallDelta {
                index,
                id,
                name,
                arguments,
            } => {
                while calls.len() <= index {
                    calls.push(ToolCall {
                        id: String::new(),
                        kind: "function".into(),
                        function: ToolFunction {
                            name: String::new(),
                            arguments: String::new(),
                        },
                    });
                }
                let call = &mut calls[index];
                if let Some(id) = id {
                    call.id = id;
                }
                if let Some(name) = name {
                    call.function.name.push_str(&name);
                }
                call.function.arguments.push_str(&arguments);
            }
            StreamEvent::Tokens(tokens) => events(LoopEvent::Tokens(tokens)),
            StreamEvent::Done(done) => finish = done,
        }
    }
    for (i, call) in calls.iter_mut().enumerate() {
        if call.id.is_empty() {
            call.id = format!("call_{i}");
        }
    }
    Ok((text, calls, finish, None))
}

/// MCP tools as OpenAI `tools` entries.
#[must_use]
pub fn openai_tools(tools: &[(String, Tool)]) -> Value {
    tools
        .iter()
        .map(|(name, tool)| {
            json!({"type": "function", "function": {
                "name": name,
                "description": tool.description.as_deref().unwrap_or(""),
                "parameters": Value::Object((*tool.input_schema).clone()),
            }})
        })
        .collect()
}

/// Empty arguments mean `{}`; anything else must be a JSON object.
pub(super) fn parse_arguments(text: &str) -> Result<JsonObject, String> {
    if text.trim().is_empty() {
        return Ok(JsonObject::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err("expected a JSON object".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// The text the model receives: text blocks as they are, other content as a short note.
pub fn result_text(result: &CallToolResult) -> String {
    let parts: Vec<String> = result
        .content
        .iter()
        .map(|block| match block {
            ContentBlock::Text(text) => text.text.clone(),
            ContentBlock::Image(image) => format!("[image ({}) not shown]", image.mime_type),
            ContentBlock::Audio(audio) => format!("[audio ({}) not shown]", audio.mime_type),
            ContentBlock::Resource(_) => "[embedded resource not shown]".into(),
            ContentBlock::ResourceLink(link) => format!("[resource link: {}]", link.uri),
            _ => "[content not shown]".into(),
        })
        .collect();
    if parts.is_empty() {
        result
            .structured_content
            .as_ref()
            .map_or_else(String::new, Value::to_string)
    } else {
        parts.join("\n")
    }
}

/// Shorter results are sent again as they are.
const REPEAT_MIN: usize = 600;

const REPEATED: &str = "Unchanged: this is exactly what the same call gave you earlier in this \
    conversation. Use that result above; there is no need to call it again.";

/// Models sometimes read the same document again and again, which fills the context with
/// copies. A long result that an earlier, identical call already put there is replaced by a
/// short note. The call itself still runs, so a changed file is sent in full.
pub(super) fn unless_repeated(messages: &[WireMessage], call: &ToolCall, text: String) -> String {
    if text.len() < REPEAT_MIN {
        return text;
    }
    let same = |earlier: &ToolCall| {
        earlier.function.name == call.function.name
            && parse_arguments(&earlier.function.arguments).ok()
                == parse_arguments(&call.function.arguments).ok()
    };
    let seen = messages.iter().enumerate().any(|(at, turn)| {
        turn.tool_calls.iter().filter(|c| same(c)).any(|earlier| {
            messages[at + 1..]
                .iter()
                .take_while(|m| m.role == "tool")
                .any(|m| m.tool_call_id.as_ref() == Some(&earlier.id) && m.content == text)
        })
    });
    if seen { REPEATED.to_owned() } else { text }
}

#[cfg(test)]
mod repeat_tests {
    use super::*;

    fn call(id: &str, arguments: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            kind: "function".into(),
            function: ToolFunction {
                name: "computer__read_file".into(),
                arguments: arguments.into(),
            },
        }
    }

    #[test]
    fn only_the_same_call_with_the_same_long_result_is_shortened() {
        let document = "line\n".repeat(200);
        let mut turn = WireMessage::new("assistant", "");
        turn.tool_calls = vec![call("a", r#"{"path":"doc.md"}"#)];
        let mut result = WireMessage::new("tool", document.clone());
        result.tool_call_id = Some("a".into());
        let messages = [turn, result];
        let again = call("b", r#"{ "path": "doc.md" }"#);
        assert_eq!(
            unless_repeated(&messages, &again, document.clone()),
            REPEATED
        );
        let changed = format!("{document}more");
        assert_eq!(unless_repeated(&messages, &again, changed.clone()), changed);
        let other = call("b", r#"{"path":"other.md"}"#);
        assert_eq!(
            unless_repeated(&messages, &other, document.clone()),
            document
        );
        assert_eq!(unless_repeated(&[], &again, document.clone()), document);
    }
}
