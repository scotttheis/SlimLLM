//! `mock-mcp --ask-client`: requests from the server to the client (task 6.10). Tools
//! `ask_sampling`, `ask_elicit` and `ask_roots` send `sampling/createMessage`,
//! `elicitation/create` and `roots/list` and return what the client answered (as JSON
//! text); `log_level` returns the level set with `logging/setLevel`. A 2026-07-28 request
//! gets the same question as an `input_required` result and the answer on its retry.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use tokio::sync::{Mutex, oneshot};

use crate::mcp::{Out, send};

pub struct Asker {
    out: Out,
    pending: Mutex<HashMap<String, oneshot::Sender<Value>>>,
    next: AtomicUsize,
    /// Last `logging/setLevel` level.
    pub level: Mutex<Option<String>>,
}

impl Asker {
    pub fn new(out: Out) -> Arc<Self> {
        Arc::new(Self {
            out,
            pending: Mutex::default(),
            next: AtomicUsize::new(1),
            level: Mutex::default(),
        })
    }

    /// Sends a request to the client and waits for its answer (`result` or `error`).
    pub async fn ask(&self, method: &str, params: Value) -> Value {
        let id = format!("srv-{}", self.next.fetch_add(1, Ordering::SeqCst));
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id.clone(), tx);
        send(
            &self.out,
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        )
        .await;
        rx.await.unwrap_or_else(|_| json!({"error": "no answer"}))
    }

    /// A response from the client; returns false if nobody waits for it.
    pub async fn deliver(&self, message: &Value) -> bool {
        let key = message["id"].as_str().unwrap_or_default().to_owned();
        let Some(tx) = self.pending.lock().await.remove(&key) else {
            return false;
        };
        let answer = message
            .get("result")
            .or_else(|| message.get("error"))
            .cloned();
        let _ = tx.send(answer.unwrap_or(Value::Null));
        true
    }
}

pub fn tools() -> Vec<Value> {
    let empty = json!({"type": "object", "properties": {}});
    ["ask_sampling", "ask_elicit", "ask_roots", "log_level"]
        .into_iter()
        .map(|name| json!({"name": name, "description": "Asks the client", "inputSchema": empty}))
        .collect()
}

/// The request (method, params) an asking tool makes of the client.
fn question(name: &str) -> Option<(&'static str, Value)> {
    Some(match name {
        "ask_sampling" => (
            "sampling/createMessage",
            json!({"messages": [{"role": "user", "content": {"type": "text", "text": "Say hi"}}],
                   "systemPrompt": "Be brief.",
                   "modelPreferences": {"hints": [{"name": "model-2"}]},
                   "maxTokens": 50}),
        ),
        "ask_elicit" => (
            "elicitation/create",
            json!({"mode": "form", "message": "Who are you?",
                   "requestedSchema": {"type": "object",
                       "properties": {"name": {"type": "string", "title": "Name"},
                                      "age": {"type": "integer"}},
                       "required": ["name"]}}),
        ),
        "ask_roots" => ("roots/list", json!({})),
        _ => return None,
    })
}

fn answered(answer: &Value) -> Value {
    json!({"content": [{"type": "text", "text": answer.to_string()}]})
}

/// Runs one of the asking tools for a `tools/call`; `None` if it names none of them.
pub async fn call(asker: &Asker, params: &Value, modern: bool) -> Option<Value> {
    let name = params["name"].as_str().unwrap_or("");
    if name == "log_level" {
        // 2026-07-28 has no `logging/setLevel`.
        let level = if modern {
            None
        } else {
            asker.level.lock().await.clone()
        };
        return Some(answered(&json!({"level": level})));
    }
    let (method, asked) = question(name)?;
    if !modern {
        return Some(answered(&asker.ask(method, asked).await));
    }
    Some(match params.pointer("/inputResponses/q") {
        Some(answer) => answered(answer),
        None => json!({"resultType": "input_required",
                       "inputRequests": {"q": {"method": method, "params": asked}},
                       "requestState": name}),
    })
}
