//! `slimllm mcp` over stdio serves both MCP eras (task 22.6). The tests write raw
//! newline-delimited JSON, so nothing here depends on what `rmcp`'s client would send.

#[allow(dead_code)]
mod common;

use std::time::Duration;

use serde_json::{Value, json};
use slimllm_core::config::Config;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::io::{DuplexStream, ReadHalf, WriteHalf};

const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";

struct Pipe {
    _tmp: tempfile::TempDir,
    reader: BufReader<ReadHalf<DuplexStream>>,
    writer: WriteHalf<DuplexStream>,
}

impl Pipe {
    async fn open() -> Self {
        let (tmp, stream) = common::raw_server(Config::default()).await;
        let (reader, writer) = tokio::io::split(stream);
        Self {
            _tmp: tmp,
            reader: BufReader::new(reader),
            writer,
        }
    }

    async fn send(&mut self, message: Value) {
        let line = format!("{message}\n");
        self.writer.write_all(line.as_bytes()).await.unwrap();
    }

    /// Sends a request and reads lines until the answer with its `id` arrives.
    async fn request(&mut self, message: Value) -> Value {
        let id = message["id"].clone();
        self.send(message).await;
        let answer = async {
            loop {
                let mut line = String::new();
                let read = self.reader.read_line(&mut line).await.unwrap();
                assert!(read > 0, "server closed the pipe");
                let value: Value = serde_json::from_str(&line).unwrap();
                if value["id"] == id {
                    return value;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), answer)
            .await
            .expect("no answer within 10 s")
    }
}

fn meta(version: &str) -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientInfo": {"name": "era-test", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

fn modern(id: u32, method: &str, mut params: Value) -> Value {
    params["_meta"] = meta(MODERN);
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn names(answer: &Value) -> Vec<&str> {
    let tools = answer["result"]["tools"].as_array().expect("a tool list");
    tools.iter().map(|t| t["name"].as_str().unwrap()).collect()
}

fn assert_tool_list(answer: &Value) {
    let names = names(answer);
    assert!(names.contains(&"list_models"), "{names:?}");
    assert!(names.is_sorted(), "not sorted by name: {names:?}");
}

#[tokio::test]
async fn modern_discover_lists_both_revisions() {
    let mut pipe = Pipe::open().await;
    let answer = pipe.request(modern(1, "server/discover", json!({}))).await;
    let versions = answer["result"]["supportedVersions"].as_array().unwrap();
    assert!(versions.contains(&json!(MODERN)), "{answer}");
    assert!(versions.contains(&json!(LEGACY)), "{answer}");
    assert_eq!(answer["result"]["resultType"], "complete");
}

#[tokio::test]
async fn modern_list_and_call_need_no_handshake() {
    let mut pipe = Pipe::open().await;
    let list = pipe.request(modern(1, "tools/list", json!({}))).await;
    assert_tool_list(&list);
    let params = json!({"name": "engine_status", "arguments": {}});
    let call = pipe.request(modern(2, "tools/call", params)).await;
    assert!(call["result"]["content"].is_array(), "{call}");
    assert_ne!(call["result"]["isError"], true, "{call}");
}

#[tokio::test]
async fn legacy_handshake_still_works() {
    let mut pipe = Pipe::open().await;
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": LEGACY,
        "capabilities": {},
        "clientInfo": {"name": "era-test", "version": "1"},
    }});
    let answer = pipe.request(hello).await;
    assert_eq!(answer["result"]["protocolVersion"], LEGACY, "{answer}");
    pipe.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        .await;
    let list = pipe
        .request(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
        .await;
    assert_tool_list(&list);
}

#[tokio::test]
async fn unknown_revision_is_refused_and_server_goes_on() {
    let mut pipe = Pipe::open().await;
    let bad = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list",
        "params": {"_meta": meta("1900-01-01")}});
    let answer = pipe.request(bad).await;
    assert_eq!(answer["error"]["code"], -32022, "{answer}");
    let supported = answer["error"]["data"]["supported"].as_array().unwrap();
    assert!(supported.contains(&json!(MODERN)), "{answer}");
    let list = pipe.request(modern(2, "tools/list", json!({}))).await;
    assert_tool_list(&list);
}

#[tokio::test]
async fn missing_capabilities_is_refused_and_server_goes_on() {
    let mut pipe = Pipe::open().await;
    let mut bad = modern(1, "tools/list", json!({}));
    bad["params"]["_meta"]
        .as_object_mut()
        .unwrap()
        .remove("io.modelcontextprotocol/clientCapabilities");
    let answer = pipe.request(bad).await;
    assert!(answer["error"]["code"].is_i64(), "{answer}");
    let list = pipe.request(modern(2, "tools/list", json!({}))).await;
    assert_tool_list(&list);
}

#[tokio::test]
async fn notification_before_the_first_request_is_harmless() {
    let mut pipe = Pipe::open().await;
    pipe.send(
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
        "params": {"requestId": 99, "_meta": meta(MODERN)}}),
    )
    .await;
    let list = pipe.request(modern(1, "tools/list", json!({}))).await;
    assert_tool_list(&list);
}
