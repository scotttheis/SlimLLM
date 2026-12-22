//! The internet tools through the tool loop: offered and run without asking when switched
//! on, unknown when switched off. Uses the mock engine and a local web page only.

use std::collections::HashSet;

use axum::http::header;
use slimllm_core::chat::{ChatClient, ChatRequest, WireMessage};
use slimllm_core::client::ClientSettings;
use slimllm_mcp::client::McpManager;
use slimllm_mcp::toolloop::{
    Approval, Approver, ChatApprovals, LoopEvent, LoopOutcome, PendingCall, ToolLoop,
};
use slimllm_mcp::web::WebTools;

/// Records every question; answers "deny" so a question would show in the result.
#[derive(Default)]
struct Recorder {
    asked: Vec<String>,
}

impl Approver for Recorder {
    async fn approve(&mut self, call: &PendingCall) -> Approval {
        self.asked.push(call.name.clone());
        Approval::Deny
    }
}

async fn page() -> String {
    let app = axum::Router::new().route(
        "/page",
        axum::routing::get(|| async {
            (
                [(header::CONTENT_TYPE, "text/html")],
                "<html><title>T</title><body><p>The secret word is plum.</p></body></html>",
            )
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/page", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

async fn run(web: Option<&WebTools>, script: &str) -> (LoopOutcome, Vec<LoopEvent>, Recorder) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    let client = ChatClient::new(&ClientSettings {
        base_url: url,
        api_key: None,
        model: None,
    })
    .unwrap();
    // No MCP servers at all: the internet tools must work on their own.
    let logs = tempfile::tempdir().unwrap();
    let (manager, _events) =
        McpManager::start(&[], logs.path().to_path_buf(), Default::default()).await;
    let enabled = HashSet::new();
    let tool_loop = ToolLoop {
        window: None,
        client: &client,
        manager: &manager,
        max_tool_rounds: 8,
        enabled: Some(&enabled),
        web,
        computer: None,
        picture: false,
        disabled: None,
    };
    let request = ChatRequest {
        model: Some("mock-model".into()),
        messages: vec![WireMessage::new("user", script)],
        ..ChatRequest::default()
    };
    let mut recorder = Recorder::default();
    let mut events = Vec::new();
    let outcome = tool_loop
        .run(
            request,
            &mut ChatApprovals::default(),
            &mut recorder,
            &mut |e| events.push(e),
        )
        .await
        .unwrap();
    (outcome, events, recorder)
}

#[tokio::test]
async fn internet_tools_run_without_asking_when_on() {
    let url = page().await;
    let web = WebTools::new().unwrap();
    let script = format!(r#"CALL internet__fetch {{"url":"{url}"}}"#);
    let (outcome, events, recorder) = run(Some(&web), &script).await;
    assert!(recorder.asked.is_empty(), "asked: {:?}", recorder.asked);
    let answer = &outcome.messages.last().unwrap().content;
    assert!(answer.contains("The secret word is plum."), "{answer}");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, LoopEvent::CallStarted(c) if c.name == "internet__fetch"))
    );
}

/// After DuckDuckGo's bot check, search is withdrawn for the rest of the turn: no more
/// searches reach the site and the model is told to answer instead of retrying.
#[tokio::test]
async fn a_throttled_search_is_not_retried_in_the_same_turn() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let app = axum::Router::new().route(
        "/html/",
        axum::routing::get(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            async {
                (
                    [(header::CONTENT_TYPE, "text/html")],
                    "<p>anomaly detected</p>",
                )
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/html/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let web = WebTools::with_search_url(&url).unwrap();
    let search = r#"CALL internet__search {"query":"x"}"#;
    let script = format!("{search}\n{search}\n{search}");
    let (outcome, _, _) = run(Some(&web), &script).await;
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "searched again after the bot check"
    );
    assert!(outcome.stopped.is_none(), "{:?}", outcome.stopped);
    let refused = outcome
        .messages
        .iter()
        .filter(|m| m.role == "tool" && m.content.contains("search is off for the rest"))
        .count();
    assert_eq!(refused, 2);
}

#[tokio::test]
async fn internet_tools_are_unknown_when_off() {
    let url = page().await;
    let script = format!(r#"CALL internet__fetch {{"url":"{url}"}}"#);
    // Switched off, no tools are offered, so the model cannot call one and nothing is read.
    let (outcome, events, _) = run(None, &script).await;
    let answer = &outcome.messages.last().unwrap().content;
    assert!(!answer.contains("plum"), "{answer}");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, LoopEvent::CallStarted(_)))
    );
}
