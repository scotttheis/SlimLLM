use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::{Args, StartupMode, run, serve_ready};

/// Sends one HTTP/1.1 request and returns (status code, body).
async fn request(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let body = body.unwrap_or("");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body.as_bytes()).await.unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.unwrap();
    let status = raw[9..12].parse().unwrap();
    let body = raw.split_once("\r\n\r\n").unwrap().1.to_owned();
    (status, body)
}

async fn start(ready: bool) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(serve_ready(listener, ready));
    port
}

async fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

#[tokio::test]
async fn health_and_models_match_engine_shape() {
    let port = start(true).await;
    let (status, body) = request(port, "GET", "/health", None).await;
    assert_eq!((status, body.as_str()), (200, r#"{"status":"ok"}"#));

    let (status, body) = request(port, "GET", "/v1/models", None).await;
    assert_eq!(status, 200);
    let models: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(models["data"][0]["id"], "mock-model");
    assert_eq!(models["data"][0]["status"]["value"], "loaded");
}

#[tokio::test]
async fn chat_without_streaming_returns_one_message() {
    let port = start(true).await;
    let (status, body) = request(
        port,
        "POST",
        "/v1/chat/completions",
        Some(r#"{"model":"m1","messages":[{"role":"user","content":"hi"}]}"#),
    )
    .await;
    assert_eq!(status, 200);
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["object"], "chat.completion");
    assert_eq!(reply["model"], "m1");
    assert_eq!(
        reply["choices"][0]["message"]["content"],
        "Hello from mock engine."
    );
}

#[tokio::test]
async fn chat_streaming_sends_sse_chunks_ending_with_done() {
    let port = start(true).await;
    let (status, body) = request(
        port,
        "POST",
        "/v1/chat/completions",
        Some(r#"{"messages":[{"role":"user","content":"hi"}],"stream":true}"#),
    )
    .await;
    assert_eq!(status, 200);
    let data: Vec<&str> = body
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .collect();
    assert_eq!(data.last(), Some(&"[DONE]"));
    let text: String = data[..data.len() - 1]
        .iter()
        .map(|chunk| serde_json::from_str::<Value>(chunk).unwrap())
        .filter_map(|chunk| {
            chunk["choices"][0]["delta"]["content"]
                .as_str()
                .map(str::to_owned)
        })
        .collect();
    assert_eq!(text, "Hello from mock engine.");
}

#[tokio::test]
async fn http_503_mode_reports_loading_then_ok() {
    let port = free_port().await;
    tokio::spawn(run(Args {
        port,
        startup_delay_ms: 400,
        crash_after_secs: None,
        startup_mode: StartupMode::Http503,
        load_delay_ms: 0,
        router: Default::default(),
    }));
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (status, body) = request(port, "GET", "/health", None).await;
    assert_eq!(status, 503);
    assert!(body.contains("Loading model"), "{body}");

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(request(port, "GET", "/health", None).await.0, 200);
}

#[tokio::test]
async fn delayed_listener_mode_refuses_connections_until_ready() {
    let port = free_port().await;
    tokio::spawn(run(Args {
        port,
        startup_delay_ms: 1000,
        crash_after_secs: None,
        startup_mode: StartupMode::DelayedListener,
        load_delay_ms: 0,
        router: Default::default(),
    }));
    tokio::time::sleep(Duration::from_millis(100)).await;
    // Windows retries a refused connect for about 2 s instead of failing at once, so a
    // short timeout counts as "not listening" too.
    let early = tokio::time::timeout(
        Duration::from_millis(300),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await;
    assert!(
        !matches!(early, Ok(Ok(_))),
        "connected before the startup delay"
    );

    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(request(port, "GET", "/health", None).await.0, 200);
}

#[tokio::test]
async fn naming_the_other_model_loads_it_and_unloads_the_first() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(super::serve_with(
        listener,
        true,
        Duration::from_millis(400),
    ));
    let statuses = || async {
        let (_, body) = request(port, "GET", "/models", None).await;
        let models: Value = serde_json::from_str(&body).unwrap();
        models["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                format!(
                    "{}={}",
                    m["id"].as_str().unwrap(),
                    m["status"]["value"].as_str().unwrap()
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        statuses().await,
        ["mock-model=loaded", "mock-model-2=unloaded"]
    );
    let chat = tokio::spawn(request(
        port,
        "POST",
        "/v1/chat/completions",
        Some(r#"{"model":"mock-model-2","messages":[{"role":"user","content":"hi"}]}"#),
    ));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        statuses().await,
        ["mock-model=unloaded", "mock-model-2=loading"]
    );
    assert_eq!(chat.await.unwrap().0, 200);
    assert_eq!(
        statuses().await,
        ["mock-model=unloaded", "mock-model-2=loaded"]
    );
}

fn tool_body(stream: bool, messages: Value) -> String {
    serde_json::json!({
        "model": "mock-model", "stream": stream, "messages": messages,
        "tools": [{"type": "function", "function": {"name": "echo", "parameters": {}}}]
    })
    .to_string()
}

#[tokio::test]
async fn scripted_tool_calls_follow_the_real_shapes() {
    let port = start(true).await;
    let script = "CALL echo {\"text\":\"hi\"}\nCALL add {\"a\":1} ;; echo {bad";
    let user = serde_json::json!([{"role": "user", "content": script}]);

    // Round 1, not streamed.
    let (_, body) = request(
        port,
        "POST",
        "/v1/chat/completions",
        Some(&tool_body(false, user.clone())),
    )
    .await;
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["choices"][0]["finish_reason"], "tool_calls");
    let message = &reply["choices"][0]["message"];
    assert_eq!(message["content"], "");
    assert_eq!(message["tool_calls"][0]["id"], "call_0_0");
    assert_eq!(message["tool_calls"][0]["function"]["name"], "echo");
    assert_eq!(
        message["tool_calls"][0]["function"]["arguments"],
        r#"{"text":"hi"}"#
    );

    // Round 2 (after one assistant tool-call turn), streamed: two calls, split arguments.
    let history = serde_json::json!([
        {"role": "user", "content": script},
        {"role": "assistant", "content": "", "tool_calls": message["tool_calls"]},
        {"role": "tool", "tool_call_id": "call_0_0", "content": "hi"}
    ]);
    let (_, body) = request(
        port,
        "POST",
        "/v1/chat/completions",
        Some(&tool_body(true, history.clone())),
    )
    .await;
    let chunks: Vec<Value> = body
        .lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .filter(|d| *d != "[DONE]")
        .map(|d| serde_json::from_str(d).unwrap())
        .collect();
    let mut calls = vec![(String::new(), String::new(), String::new()); 2];
    for chunk in &chunks {
        for delta in chunk["choices"][0]["delta"]["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let call = &mut calls[delta["index"].as_u64().unwrap() as usize];
            if let Some(id) = delta["id"].as_str() {
                call.0 = id.to_owned();
                call.1 = delta["function"]["name"].as_str().unwrap().to_owned();
            }
            call.2
                .push_str(delta["function"]["arguments"].as_str().unwrap());
        }
    }
    assert_eq!(
        calls,
        [
            ("call_1_0".into(), "add".into(), r#"{"a":1}"#.into()),
            ("call_1_1".into(), "echo".into(), "{bad".into())
        ]
    );
    assert!(chunks.len() > 4, "arguments arrive in pieces");
    assert_eq!(
        chunks.last().unwrap()["choices"][0]["finish_reason"],
        "tool_calls"
    );

    // Script used up: text quoting the tool results of the last round.
    let mut done = history.as_array().unwrap().clone();
    done.push(serde_json::json!({"role": "assistant", "content": "", "tool_calls": []}));
    done.push(serde_json::json!({"role": "tool", "tool_call_id": "call_1_0", "content": "3"}));
    done.push(serde_json::json!({"role": "tool", "tool_call_id": "call_1_1", "content": "error"}));
    let (_, body) = request(
        port,
        "POST",
        "/v1/chat/completions",
        Some(&tool_body(false, Value::Array(done))),
    )
    .await;
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["choices"][0]["finish_reason"], "stop");
    assert_eq!(
        reply["choices"][0]["message"]["content"],
        "Tool result: 3 | error"
    );
}

#[tokio::test]
async fn loop_calls_every_round_and_no_tools_means_plain_text() {
    let port = start(true).await;
    let mut messages = vec![serde_json::json!({"role": "user", "content": "LOOP echo {}"})];
    for _ in 0..3 {
        messages.push(serde_json::json!({"role": "assistant", "content": "", "tool_calls": [{}]}));
        messages.push(serde_json::json!({"role": "tool", "tool_call_id": "x", "content": "ok"}));
    }
    let (_, body) = request(
        port,
        "POST",
        "/v1/chat/completions",
        Some(&tool_body(false, Value::Array(messages))),
    )
    .await;
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        reply["choices"][0]["message"]["tool_calls"][0]["id"],
        "call_3_0"
    );

    // The same script without `tools` is just a message.
    let plain = r#"{"messages":[{"role":"user","content":"CALL echo {}"}]}"#;
    let (_, body) = request(port, "POST", "/v1/chat/completions", Some(plain)).await;
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        reply["choices"][0]["message"]["content"],
        "Hello from mock engine."
    );
}
