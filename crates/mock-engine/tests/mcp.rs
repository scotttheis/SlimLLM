//! The `mock-mcp` binary over stdio: handshake, tools, progress, cancel, resources, prompts.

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

#[tokio::test]
async fn handshake_tools_resources_and_prompts() {
    let mut server = Server::start(&[]);
    let init = server
        .request(
            1,
            "initialize",
            json!({"protocolVersion": "2026-07-28", "capabilities": {},
                                         "clientInfo": {"name": "t", "version": "1"}}),
        )
        .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(init["result"]["serverInfo"]["name"], "mock-mcp");
    server
        .send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        .await;

    let tools = server.request(2, "tools/list", json!({})).await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["echo", "add", "slow", "fail"]);

    let call = |id, name: &str, args: Value| (id, json!({"name": name, "arguments": args}));
    let (id, params) = call(3, "echo", json!({"text": "hi"}));
    let reply = server.request(id, "tools/call", params).await;
    assert_eq!(reply["result"]["content"][0]["text"], "hi");
    let (id, params) = call(4, "add", json!({"a": 2, "b": 3.5}));
    let reply = server.request(id, "tools/call", params).await;
    assert_eq!(reply["result"]["content"][0]["text"], "5.5");
    let (id, params) = call(5, "fail", json!({}));
    let reply = server.request(id, "tools/call", params).await;
    assert_eq!(reply["result"]["isError"], true);
    let (id, params) = call(6, "nope", json!({}));
    let reply = server.request(id, "tools/call", params).await;
    assert_eq!(reply["error"]["code"], -32602);

    let reply = server
        .request(7, "resources/read", json!({"uri": "mock://hello"}))
        .await;
    assert_eq!(reply["result"]["contents"][0]["text"], "Hello, world");
    let reply = server
        .request(8, "resources/read", json!({"uri": "mock://items/42"}))
        .await;
    assert_eq!(reply["result"]["contents"][0]["text"], "Item 42");
    let reply = server
        .request(9, "resources/templates/list", json!({}))
        .await;
    assert_eq!(
        reply["result"]["resourceTemplates"][0]["uriTemplate"],
        "mock://items/{id}"
    );
    let reply = server
        .request(
            10,
            "prompts/get",
            json!({"name": "greet", "arguments": {"name": "Ada"}}),
        )
        .await;
    assert_eq!(
        reply["result"]["messages"][0]["content"]["text"],
        "Please greet Ada."
    );
    let reply = server.request(11, "nothing/here", json!({})).await;
    assert_eq!(reply["error"]["code"], -32601);
}

#[tokio::test]
async fn slow_reports_progress_and_can_be_cancelled() {
    let mut server = Server::start(&[]);
    server
        .send(
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "slow", "arguments": {"seconds": 0.6}, "_meta": {"progressToken": "p1"}}}),
        )
        .await;
    let mut progress = 0;
    loop {
        let message = server.next().await;
        if message["method"] == "notifications/progress" {
            assert_eq!(message["params"]["progressToken"], "p1");
            progress += 1;
        } else {
            assert_eq!(
                message["result"]["content"][0]["text"],
                "slow done after 0.6 s"
            );
            break;
        }
    }
    assert_eq!(progress, 3);

    // Cancelled: no answer for request 2; request 3 is still served.
    server
        .send(
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "slow", "arguments": {"seconds": 5}}}),
        )
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    server
        .send(
            json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                     "params": {"requestId": 2, "reason": "test"}}),
        )
        .await;
    let reply = server.request(3, "ping", json!({})).await;
    assert_eq!(reply["result"], json!({}));
    let quiet = tokio::time::timeout(Duration::from_millis(5500), server.output.next_line()).await;
    assert!(quiet.is_err(), "cancelled request answered: {quiet:?}");
}

#[tokio::test]
async fn start_failure_and_crash_options() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_mock-mcp"))
        .arg("--fail-start")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));

    let mut server = Server::start(&["--crash-after-calls", "1"]);
    let reply = server
        .request(
            1,
            "tools/call",
            json!({"name": "echo", "arguments": {"text": "x"}}),
        )
        .await;
    assert_eq!(reply["result"]["content"][0]["text"], "x");
    let end = tokio::time::timeout(Duration::from_secs(5), server.output.next_line())
        .await
        .unwrap()
        .unwrap();
    assert!(end.is_none(), "stdout closes when it crashes");
}
