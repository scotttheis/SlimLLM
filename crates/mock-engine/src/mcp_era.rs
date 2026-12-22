//! `mock-mcp --era`: MCP revision 2026-07-28 (modern) beside 2025-11-25 (legacy). A modern
//! request has no handshake and carries its version and capabilities in `params._meta`.

use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::mcp::{Out, Reply, Tools, handle, send};

const MODERN: &str = "2026-07-28";
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SUBSCRIPTION_KEY: &str = "io.modelcontextprotocol/subscriptionId";

/// Which revisions the server speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Era {
    #[default]
    Legacy,
    Modern,
    Dual,
}

/// Whether this request is answered the modern way.
pub(crate) fn is_modern(era: Era, params: &Value) -> bool {
    match era {
        Era::Legacy => false,
        Era::Modern => true,
        Era::Dual => params["_meta"].get(VERSION_KEY).is_some(),
    }
}

/// The `_meta` every modern request must carry.
fn check(params: &Value) -> Result<(), (i64, String, Option<Value>)> {
    let meta = &params["_meta"];
    let (Some(version), Some(_)) = (meta[VERSION_KEY].as_str(), meta.get(CAPABILITIES_KEY)) else {
        let text = "Missing protocolVersion or clientCapabilities in _meta";
        return Err((-32602, text.into(), None));
    };
    if version != MODERN {
        let data = json!({"supported": [MODERN], "requested": version});
        return Err((-32022, "Unsupported protocol version".into(), Some(data)));
    }
    Ok(())
}

/// Answers one request in the revision it was made in.
pub(crate) async fn respond(
    era: Era,
    method: &str,
    params: &Value,
    out: &Out,
    tools: &Tools,
) -> Reply {
    if !is_modern(era, params) {
        return handle(method, params, out, tools, false).await;
    }
    let not_found = || (-32601, format!("Method not found: {method}"), None);
    if method == "initialize" {
        return Err(not_found());
    }
    check(params)?;
    match method {
        "server/discover" => Ok(discover(era)),
        "ping" | "logging/setLevel" => Err(not_found()),
        _ => {
            let mut result = handle(method, params, out, tools, true).await?;
            if let Some(fields) = result.as_object_mut() {
                fields
                    .entry("resultType")
                    .or_insert_with(|| json!("complete"));
                if method.ends_with("/list") {
                    fields.insert("ttlMs".into(), json!(0));
                    fields.insert("cacheScope".into(), json!("private"));
                }
            }
            Ok(result)
        }
    }
}

fn discover(era: Era) -> Value {
    let versions: &[&str] = match era {
        Era::Dual => &[MODERN, "2025-11-25"],
        _ => &[MODERN],
    };
    let server = json!({"name": "mock-mcp", "version": "0.1.0"});
    // The spec puts the server's name in `_meta`, which is where rmcp reads it.
    json!({"resultType": "complete", "supportedVersions": versions,
           "capabilities": {"tools": {"listChanged": true}, "resources": {"listChanged": true},
                            "prompts": {"listChanged": true}},
           "serverInfo": server, "_meta": {"io.modelcontextprotocol/serverInfo": server},
           "ttlMs": 0, "cacheScope": "private"})
}

/// Open `subscriptions/listen` requests: id, and whether it asked for tool list changes.
pub(crate) type Listeners = Mutex<Vec<(Value, bool)>>;

/// Takes a valid modern `subscriptions/listen`: acknowledges it and leaves it unanswered.
pub(crate) async fn listen(
    era: Era,
    id: &Value,
    method: &str,
    params: &Value,
    out: &Out,
    tools: &Tools,
) -> bool {
    if method != "subscriptions/listen" || !is_modern(era, params) || check(params).is_err() {
        return false;
    }
    let mut agreed = serde_json::Map::new();
    for key in [
        "toolsListChanged",
        "resourcesListChanged",
        "promptsListChanged",
    ] {
        if params["notifications"][key] == true {
            agreed.insert(key.into(), json!(true));
        }
    }
    let wants_tools = agreed.contains_key("toolsListChanged");
    let ack = json!({"_meta": {SUBSCRIPTION_KEY: id}, "notifications": agreed});
    notify(out, "notifications/subscriptions/acknowledged", ack).await;
    tools.listeners.lock().await.push((id.clone(), wants_tools));
    true
}

async fn notify(out: &Out, method: &str, params: Value) {
    send(
        out,
        &json!({"jsonrpc": "2.0", "method": method, "params": params}),
    )
    .await;
}

/// `notifications/cancelled` naming a listen request ends it.
pub(crate) async fn unlisten(tools: &Tools, id: &str) {
    let mut listeners = tools.listeners.lock().await;
    listeners.retain(|(listener, _)| listener.to_string().as_str() != id);
}

/// Tells every listener that asked about tools that the tool list changed.
pub(crate) async fn tools_changed(tools: &Tools, out: &Out) {
    for (id, wants_tools) in tools.listeners.lock().await.iter() {
        if *wants_tools {
            let params = json!({"_meta": {SUBSCRIPTION_KEY: id}});
            notify(out, "notifications/tools/list_changed", params).await;
        }
    }
}
