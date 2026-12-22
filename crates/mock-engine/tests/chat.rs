//! `slimllm_core::chat` against the mock engine: streaming, history, cancel, errors.

use std::time::{Duration, Instant};

use slimllm_core::chat::{ChatClient, ChatRequest, StreamEvent, WireMessage};
use slimllm_core::client::ClientSettings;
use tokio::net::TcpListener;

async fn start_mock() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(mock_engine::serve_ready(listener, true));
    format!("http://127.0.0.1:{port}")
}

fn client(base_url: &str) -> ChatClient {
    ChatClient::new(&ClientSettings {
        base_url: base_url.to_owned(),
        api_key: Some("sl-test".into()),
        model: None,
    })
    .unwrap()
}

fn request(messages: &[(&str, &str)]) -> ChatRequest {
    ChatRequest {
        model: Some("mock-model".into()),
        messages: messages
            .iter()
            .map(|(role, text)| WireMessage::new(role, *text))
            .collect(),
        ..ChatRequest::default()
    }
}

#[tokio::test]
async fn streams_the_answer_and_the_speed() {
    let url = start_mock().await;
    let mut stream = client(&url)
        .stream(&request(&[("user", "hi")]))
        .await
        .unwrap();
    let mut text = String::new();
    let mut finish = None;
    while let Some(event) = stream.next().await {
        match event.unwrap() {
            StreamEvent::Content(piece) => text.push_str(&piece),
            StreamEvent::Done(done) => finish = Some(done),
            other @ (StreamEvent::ToolCallDelta { .. } | StreamEvent::Tokens(_)) => {
                panic!("not asked for: {other:?}")
            }
        }
    }
    assert_eq!(text, "Hello from mock engine.");
    let finish = finish.expect("Done event");
    assert_eq!(finish.finish_reason.as_deref(), Some("stop"));
    assert_eq!(finish.tokens_per_sec, Some(123.5));
}

#[tokio::test]
async fn whole_history_is_sent() {
    let url = start_mock().await;
    let messages = [("user", "a"), ("assistant", "b"), ("user", "COUNT")];
    let mut stream = client(&url).stream(&request(&messages)).await.unwrap();
    let first = stream.next().await.unwrap().unwrap();
    assert_eq!(first, StreamEvent::Content("messages: 3".into()));
}

#[tokio::test]
async fn dropping_the_stream_stops_the_server_reply() {
    let url = start_mock().await;
    let started = Instant::now();
    let mut stream = client(&url)
        .stream(&request(&[("user", "SLOW")]))
        .await
        .unwrap();
    for _ in 0..2 {
        assert!(matches!(
            stream.next().await,
            Some(Ok(StreamEvent::Content(_)))
        ));
    }
    drop(stream);

    // The full SLOW reply takes 5 s; the mock must see the cancel long before that.
    let stats_url = format!("{url}/mock/stats");
    loop {
        let stats: serde_json::Value = reqwest_get(&stats_url).await;
        if stats["cancelled"] == 1 {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "server never saw the cancel: {stats}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn reqwest_get(url: &str) -> serde_json::Value {
    // Plain TCP GET keeps reqwest out of this crate's dependencies.
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut socket = tokio::net::TcpStream::connect(host).await.unwrap();
    let head = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    socket.write_all(head.as_bytes()).await.unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).await.unwrap();
    let body = response.split_once("\r\n\r\n").unwrap().1;
    serde_json::from_str(body).unwrap()
}

#[tokio::test]
async fn unreachable_server_is_a_clear_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let Err(error) = client(&url).stream(&request(&[("user", "hi")])).await else {
        panic!("expected an error");
    };
    assert!(
        error.to_string().contains("cannot reach the server"),
        "{error}"
    );
}
