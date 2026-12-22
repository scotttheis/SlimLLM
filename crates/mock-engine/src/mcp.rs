//! `mock-mcp`: a small stdio MCP server for tests (task 6.2). Hand-written JSON-RPC, so the
//! SDK used by SlimLLM is tested against something it did not generate. Speaks the
//! `initialize` handshake of MCP revision 2025-11-25 (answering with the client's version
//! when it is one it knows). `--era` also gives it revision 2026-07-28 (see `mcp_era`).
//!
//! Tools: `echo` (returns its `text`), `add` (`a` + `b`), `slow` (sleeps `seconds`, sends
//! progress notifications, can be cancelled), `fail` (an error result). Resource
//! `mock://hello`, template `mock://items/{id}`, prompt `greet` (argument `name`).

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::mcp_ask::{self, Asker};
pub use crate::mcp_era::Era;
use crate::mcp_era::{self, Listeners};

const VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

#[derive(Clone, Debug, Default, clap::Parser)]
#[command(name = "mock-mcp", about = "Fake MCP server (stdio) for SlimLLM tests")]
pub struct McpArgs {
    /// Print an error to stderr and exit with code 2 before reading anything.
    #[arg(long)]
    pub fail_start: bool,
    /// Exit with code 3 when this many tool calls have been answered (crash tests).
    #[arg(long)]
    pub crash_after_calls: Option<usize>,
    /// Add a tool `grow`; calling it adds a tool `extra` and sends
    /// `notifications/tools/list_changed` (list-change tests).
    #[arg(long)]
    pub dynamic_tools: bool,
    /// Add tools that send requests to the client (sampling, elicitation, roots) and
    /// report the logging level (task 6.10).
    #[arg(long)]
    pub ask_client: bool,
    /// Read requests but never answer any (a hung server; start-timeout tests).
    #[arg(long)]
    pub silent: bool,
    /// Answer everything except the resource, template and prompt lists (a server that
    /// ignores methods it lacks instead of answering "method not found").
    #[arg(long)]
    pub silent_lists: bool,
    /// Which MCP revisions to speak: 2025-11-25 (legacy), 2026-07-28 (modern) or both.
    #[arg(long, value_enum, default_value = "legacy")]
    pub era: Era,
}

const LIST_METHODS: [&str; 3] = ["resources/list", "resources/templates/list", "prompts/list"];

pub(crate) type Out = Arc<Mutex<Pin<Box<dyn AsyncWrite + Send>>>>;

pub(crate) async fn send(out: &Out, message: &Value) {
    let mut line = message.to_string();
    line.push('\n');
    let mut out = out.lock().await;
    let _ = out.write_all(line.as_bytes()).await;
    let _ = out.flush().await;
}

/// Serves on stdin/stdout until stdin closes.
pub async fn run(args: McpArgs) -> std::io::Result<()> {
    if args.fail_start {
        eprintln!("mock-mcp: failing at start on purpose");
        std::process::exit(2);
    }
    eprintln!("mock-mcp: pid {}", std::process::id());
    let out: Out = Arc::new(Mutex::new(Box::pin(tokio::io::stdout())));
    let running: Arc<Mutex<HashMap<String, JoinHandle<()>>>> = Arc::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let asker = args.ask_client.then(|| Asker::new(out.clone()));
    let tools_state = Arc::new(Tools::new(args.dynamic_tools, asker.clone()));
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            send(
                &out,
                &json!({"jsonrpc": "2.0", "id": null,
                               "error": {"code": -32700, "message": "parse error"}}),
            )
            .await;
            continue;
        };
        let method = message["method"].as_str().unwrap_or("").to_owned();
        let Some(id) = message.get("id").cloned() else {
            // A notification. Cancellation stops the request without an answer (spec).
            if method == "notifications/cancelled" {
                let key = message["params"]["requestId"].to_string();
                mcp_era::unlisten(&tools_state, &key).await;
                if let Some(task) = running.lock().await.remove(&key) {
                    task.abort();
                    eprintln!("mock-mcp: cancelled request {key}");
                }
            }
            continue;
        };
        if args.silent || (args.silent_lists && LIST_METHODS.contains(&method.as_str())) {
            continue;
        }
        if method.is_empty() {
            // A response to one of our requests (or to nothing we sent).
            if let Some(asker) = &asker {
                asker.deliver(&message).await;
            }
            continue;
        }
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        // Answered here, in reading order, so a following `grow` finds the listener.
        if mcp_era::listen(args.era, &id, &method, &params, &out, &tools_state).await {
            continue;
        }
        let (out2, running2, calls2) = (out.clone(), running.clone(), calls.clone());
        let (era, tools2) = (args.era, tools_state.clone());
        let crash_after = args.crash_after_calls;
        let key = id.to_string();
        let task = tokio::spawn(async move {
            let reply = match mcp_era::respond(era, &method, &params, &out2, &tools2).await {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err((code, text, data)) => {
                    let mut error = json!({"code": code, "message": text});
                    if let Some(data) = data {
                        error["data"] = data;
                    }
                    json!({"jsonrpc": "2.0", "id": id, "error": error})
                }
            };
            running2.lock().await.remove(&id.to_string());
            send(&out2, &reply).await;
            if method == "tools/call" {
                let done = calls2.fetch_add(1, Ordering::SeqCst) + 1;
                if crash_after.is_some_and(|n| done >= n) {
                    eprintln!("mock-mcp: simulated crash after {done} calls");
                    std::process::exit(3);
                }
            }
        });
        running.lock().await.insert(key, task);
    }
    Ok(())
}

/// A result, or an error's code, message and optional `data`.
pub(crate) type Reply = Result<Value, (i64, String, Option<Value>)>;

/// Which tools exist: the four fixed ones, plus `grow` and later `extra` with `--dynamic-tools`.
pub(crate) struct Tools {
    dynamic: bool,
    grown: AtomicBool,
    ask: Option<Arc<Asker>>,
    pub(crate) listeners: Listeners,
}

impl Tools {
    pub(crate) fn new(dynamic: bool, ask: Option<Arc<Asker>>) -> Self {
        Self {
            dynamic,
            grown: AtomicBool::new(false),
            ask,
            listeners: Listeners::default(),
        }
    }
}

/// Answers one request the 2025-11-25 way; `modern` only changes how tools talk back.
pub(crate) async fn handle(
    method: &str,
    params: &Value,
    out: &Out,
    state: &Tools,
    modern: bool,
) -> Reply {
    match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let version = if VERSIONS.contains(&asked) {
                asked
            } else {
                "2025-11-25"
            };
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": true}, "logging": {},
                                 "resources": {"listChanged": true}, "prompts": {"listChanged": true}},
                "serverInfo": {"name": "mock-mcp", "version": "0.1.0"}
            }))
        }
        "ping" => Ok(json!({})),
        "logging/setLevel" => {
            if let Some(asker) = &state.ask {
                *asker.level.lock().await = params["level"].as_str().map(str::to_owned);
            }
            Ok(json!({}))
        }
        "tools/list" => Ok(json!({"tools": tools(state)})),
        "tools/call" => call_tool(params, out, state, modern).await,
        "resources/list" => Ok(json!({"resources": [{
            "uri": "mock://hello", "name": "hello", "mimeType": "text/plain",
            "description": "A greeting", "size": 12}]})),
        "resources/templates/list" => Ok(json!({"resourceTemplates": [{
            "uriTemplate": "mock://items/{id}", "name": "item", "mimeType": "text/plain"}]})),
        "resources/read" => {
            let uri = params["uri"].as_str().unwrap_or("");
            let text = if uri == "mock://hello" {
                "Hello, world".to_owned()
            } else if let Some(id) = uri.strip_prefix("mock://items/") {
                format!("Item {id}")
            } else {
                return Err((-32002, format!("Resource not found: {uri}"), None));
            };
            Ok(json!({"contents": [{"uri": uri, "mimeType": "text/plain", "text": text}]}))
        }
        "prompts/list" => Ok(json!({"prompts": [{
            "name": "greet", "description": "Greets someone",
            "arguments": [{"name": "name", "description": "Who to greet", "required": true}]}]})),
        "prompts/get" => {
            if params["name"] != "greet" {
                return Err((-32602, "Unknown prompt".into(), None));
            }
            let name = params["arguments"]["name"].as_str().unwrap_or("friend");
            Ok(json!({"description": "Greets someone", "messages": [{
                "role": "user", "content": {"type": "text", "text": format!("Please greet {name}.")}}]}))
        }
        _ => Err((-32601, format!("Method not found: {method}"), None)),
    }
}

fn tools(state: &Tools) -> Value {
    let schema = |properties: Value, required: Value| json!({"type": "object", "properties": properties, "required": required});
    let mut tools = json!([
        {"name": "echo", "description": "Returns its text",
         "inputSchema": schema(json!({"text": {"type": "string"}}), json!(["text"])),
         "annotations": {"readOnlyHint": true}},
        {"name": "add", "description": "Adds two numbers",
         "inputSchema": schema(json!({"a": {"type": "number"}, "b": {"type": "number"}}), json!(["a", "b"])),
         "annotations": {"readOnlyHint": true}},
        {"name": "slow", "description": "Waits, reporting progress",
         "inputSchema": schema(json!({"seconds": {"type": "number"}}), json!([]))},
        {"name": "fail", "description": "Always fails",
         "inputSchema": schema(json!({}), json!([]))}
    ]);
    let list = tools.as_array_mut().expect("array");
    if state.dynamic {
        list.push(json!({"name": "grow", "description": "Adds the tool extra",
                         "inputSchema": schema(json!({}), json!([]))}));
    }
    if state.ask.is_some() {
        list.extend(mcp_ask::tools());
    }
    if state.grown.load(Ordering::SeqCst) {
        list.push(json!({"name": "extra", "description": "Exists after grow",
                         "inputSchema": schema(json!({}), json!([]))}));
    }
    tools
}

fn text(text: impl Into<String>) -> Value {
    json!({"content": [{"type": "text", "text": text.into()}]})
}

async fn call_tool(params: &Value, out: &Out, state: &Tools, modern: bool) -> Reply {
    let args = &params["arguments"];
    if let Some(asker) = &state.ask
        && let Some(result) = mcp_ask::call(asker, params, modern).await
    {
        return Ok(result);
    }
    match params["name"].as_str().unwrap_or("") {
        "echo" => Ok(text(args["text"].as_str().unwrap_or(""))),
        "add" => match (args["a"].as_f64(), args["b"].as_f64()) {
            (Some(a), Some(b)) => Ok(text((a + b).to_string())),
            _ => Err((-32602, "add needs numbers a and b".into(), None)),
        },
        "grow" if state.dynamic => {
            state.grown.store(true, Ordering::SeqCst);
            if !modern {
                send(
                    out,
                    &json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}),
                )
                .await;
            }
            mcp_era::tools_changed(state, out).await;
            Ok(text("grown"))
        }
        "extra" if state.grown.load(Ordering::SeqCst) => Ok(text("extra here")),
        "fail" => {
            let mut result = text("fail: this tool always fails");
            result["isError"] = json!(true);
            Ok(result)
        }
        "slow" => {
            let seconds = args["seconds"].as_f64().unwrap_or(5.0).max(0.0);
            let steps = (seconds * 5.0).ceil() as u64;
            let token = params.pointer("/_meta/progressToken").cloned();
            for step in 1..=steps {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if let Some(token) = &token {
                    send(
                        out,
                        &json!({"jsonrpc": "2.0", "method": "notifications/progress",
                        "params": {"progressToken": token, "progress": step, "total": steps,
                                   "message": format!("step {step} of {steps}")}}),
                    )
                    .await;
                }
            }
            Ok(text(format!("slow done after {seconds} s")))
        }
        other => Err((-32602, format!("Unknown tool: {other}"), None)),
    }
}
