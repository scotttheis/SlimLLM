//! The `mock-mcp --era` modes over stdio: MCP 2026-07-28 beside 2025-11-25.

use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

struct Server {
    _child: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}

impl Server {
    fn start(args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mock-mcp"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        Self {
            _child: child,
            input,
            output,
        }
    }

    async fn send(&mut self, message: Value) {
        let line = format!("{message}\n");
        self.input.write_all(line.as_bytes()).await.unwrap();
    }

    async fn next(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(10), self.output.next_line())
            .await
            .expect("mock-mcp answers")
            .unwrap()
            .expect("mock-mcp still running");
        serde_json::from_str(&line).unwrap()
    }

    async fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        let reply = self.next().await;
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }
}

/// `params` with the `_meta` of a modern request for `version`.
fn at_version(version: &str, mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities":
            {"sampling": {}, "elicitation": {}, "roots": {}}
    });
    params
}

fn modern(params: Value) -> Value {
    at_version("2026-07-28", params)
}

fn echo() -> Value {
    json!({"name": "echo", "arguments": {"text": "hi"}})
}

#[tokio::test]
async fn modern_discover_and_calls_without_a_handshake() {
    let mut server = Server::start(&["--era", "modern"]);
    let found = server
        .request(1, "server/discover", modern(json!({})))
        .await;
    let result = &found["result"];
    assert_eq!(result["supportedVersions"], json!(["2026-07-28"]));
    assert_eq!(result["capabilities"]["tools"]["listChanged"], true);
    assert_eq!(result["serverInfo"]["name"], "mock-mcp");
    assert_eq!(result["ttlMs"], 0);
    assert_eq!(result["cacheScope"], "private");

    let list = server.request(2, "tools/list", modern(json!({}))).await;
    assert_eq!(list["result"]["resultType"], "complete");
    assert_eq!(list["result"]["cacheScope"], "private");

    let called = server.request(3, "tools/call", modern(echo())).await;
    assert_eq!(called["result"]["resultType"], "complete");
    assert_eq!(called["result"]["content"][0]["text"], "hi");
}

#[tokio::test]
async fn modern_refuses_what_is_legacy_or_unknown() {
    let mut server = Server::start(&["--era", "modern"]);
    let old = server
        .request(1, "tools/list", at_version("1900-01-01", json!({})))
        .await;
    assert_eq!(old["error"]["code"], -32022);
    assert_eq!(old["error"]["data"]["supported"], json!(["2026-07-28"]));
    assert_eq!(old["error"]["data"]["requested"], "1900-01-01");

    let init = json!({"protocolVersion": "2025-11-25", "capabilities": {}});
    let refused = server.request(2, "initialize", init).await;
    assert_eq!(refused["error"]["code"], -32601);
    let bare = server.request(3, "tools/list", json!({})).await;
    assert_eq!(bare["error"]["code"], -32602);
    for (id, method) in [(4, "ping"), (5, "logging/setLevel")] {
        let gone = server.request(id, method, modern(json!({}))).await;
        assert_eq!(gone["error"]["code"], -32601, "{method}");
    }
}

#[tokio::test]
async fn legacy_has_no_discover() {
    let mut server = Server::start(&[]);
    let refused = server
        .request(1, "server/discover", modern(json!({})))
        .await;
    assert_eq!(refused["error"]["code"], -32601);
    let called = server.request(2, "tools/call", modern(echo())).await;
    assert!(called["result"].get("resultType").is_none(), "{called}");
}

#[tokio::test]
async fn dual_answers_both() {
    let mut server = Server::start(&["--era", "dual"]);
    let found = server
        .request(1, "server/discover", modern(json!({})))
        .await;
    assert_eq!(
        found["result"]["supportedVersions"],
        json!(["2026-07-28", "2025-11-25"])
    );
    let init = json!({"protocolVersion": "2025-11-25", "capabilities": {}});
    let init = server.request(2, "initialize", init).await;
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    let called = server.request(3, "tools/call", echo()).await;
    assert_eq!(called["result"]["content"][0]["text"], "hi");
    assert!(called["result"].get("resultType").is_none(), "{called}");
}

#[tokio::test]
async fn modern_asks_in_a_result_and_finishes_on_the_retry() {
    let mut server = Server::start(&["--era", "modern", "--ask-client"]);
    let call = json!({"name": "ask_elicit", "arguments": {}});
    let asked = server.request(1, "tools/call", modern(call.clone())).await;
    let result = &asked["result"];
    assert_eq!(result["resultType"], "input_required");
    assert_eq!(result["inputRequests"]["q"]["method"], "elicitation/create");
    assert_eq!(result["requestState"], "ask_elicit");

    let mut retry = call;
    retry["requestState"] = result["requestState"].clone();
    retry["inputResponses"] = json!({"q": {"action": "accept", "content": {"name": "Ada"}}});
    let done = server.request(2, "tools/call", modern(retry)).await;
    assert_eq!(done["result"]["resultType"], "complete");
    let text = done["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Ada"), "{text}");

    let level = json!({"name": "log_level", "arguments": {}});
    let level = server.request(3, "tools/call", modern(level)).await;
    assert_eq!(level["result"]["content"][0]["text"], r#"{"level":null}"#);
}

#[tokio::test]
async fn modern_listeners_hear_of_new_tools_until_cancelled() {
    let mut server = Server::start(&["--era", "modern", "--dynamic-tools"]);
    let filter = json!({"notifications": {"toolsListChanged": true,
                                          "resourceSubscriptions": ["mock://hello"]}});
    server
        .send(
            json!({"jsonrpc": "2.0", "id": 7, "method": "subscriptions/listen",
                     "params": modern(filter)}),
        )
        .await;
    let ack = server.next().await;
    assert_eq!(ack["method"], "notifications/subscriptions/acknowledged");
    let key = "io.modelcontextprotocol/subscriptionId";
    assert_eq!(ack["params"]["_meta"][key], 7);
    assert_eq!(
        ack["params"]["notifications"],
        json!({"toolsListChanged": true})
    );

    let grow = json!({"name": "grow", "arguments": {}});
    server
        .send(json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call",
                     "params": modern(grow.clone())}))
        .await;
    let changed = server.next().await;
    assert_eq!(changed["method"], "notifications/tools/list_changed");
    assert_eq!(changed["params"]["_meta"][key], 7);
    assert_eq!(server.next().await["id"], 8);

    server
        .send(
            json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                     "params": {"requestId": 7}}),
        )
        .await;
    // Only the answer: nobody listens any more.
    server.request(9, "tools/call", modern(grow)).await;
}
