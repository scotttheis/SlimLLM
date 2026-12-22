//! The built-in picture tool in the tool loop, and the prompt writer. Mock engine only.

use serde_json::Value;
use slimllm_core::chat::{ChatClient, ChatRequest, WireMessage};
use slimllm_core::client::ClientSettings;
use slimllm_mcp::client::McpManager;
use slimllm_mcp::picture::{RESULT_TEXT, write_prompt};
use slimllm_mcp::toolloop::{
    Approval, Approver, ChatApprovals, LoopEvent, LoopOutcome, PendingCall, ToolLoop,
};

struct Deny;

impl Approver for Deny {
    async fn approve(&mut self, _: &PendingCall) -> Approval {
        Approval::Deny
    }
}

async fn engine() -> (String, ChatClient) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    let client = client(&url);
    (url, client)
}

fn client(url: &str) -> ChatClient {
    ChatClient::new(&ClientSettings {
        base_url: url.to_owned(),
        api_key: None,
        model: None,
    })
    .unwrap()
}

/// How many chat requests the engine got.
async fn requests(url: &str) -> u64 {
    let stats: Value = reqwest::get(format!("{url}/mock/stats"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    stats["started"].as_u64().unwrap()
}

async fn run(picture: bool, script: &str) -> (LoopOutcome, Vec<LoopEvent>, u64) {
    let (url, client) = engine().await;
    let logs = tempfile::tempdir().unwrap();
    let (manager, _events) =
        McpManager::start(&[], logs.path().to_path_buf(), Default::default()).await;
    let tool_loop = ToolLoop {
        window: None,
        client: &client,
        manager: &manager,
        max_tool_rounds: 8,
        enabled: None,
        web: None,
        computer: None,
        picture,
        disabled: None,
    };
    let request = ChatRequest {
        model: Some("mock-model".into()),
        messages: vec![WireMessage::new("user", script)],
        ..ChatRequest::default()
    };
    let mut events = Vec::new();
    let outcome = tool_loop
        .run(
            request,
            &mut ChatApprovals::default(),
            &mut Deny,
            &mut |e| events.push(e),
        )
        .await
        .unwrap();
    let asked = requests(&url).await;
    (outcome, events, asked)
}

fn results(outcome: &LoopOutcome) -> Vec<&str> {
    outcome
        .messages
        .iter()
        .filter(|m| m.role == "tool")
        .map(|m| m.content.as_str())
        .collect()
}

#[tokio::test]
async fn the_tool_is_offered_only_when_on() {
    // The mock engine answers a script only when the request offers tools.
    let script = r#"CALL picture__draw {"prompt":"a fox"}"#;
    let (outcome, events, asked) = run(false, script).await;
    assert_eq!(outcome.picture, None);
    assert!(results(&outcome).is_empty());
    assert_eq!(asked, 1);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, LoopEvent::CallStarted(_)))
    );
}

#[tokio::test]
async fn a_call_ends_the_turn_with_the_prompt() {
    let script = r#"CALL picture__draw {"prompt":" \"a fox in the snow\" "}"#;
    let (outcome, _, asked) = run(true, script).await;
    assert_eq!(outcome.picture.as_deref(), Some("a fox in the snow"));
    assert_eq!(asked, 1);
    assert_eq!(outcome.messages.len(), 2);
    assert_eq!(
        outcome.messages[0].tool_calls[0].function.name,
        "picture__draw"
    );
    assert_eq!(results(&outcome), [RESULT_TEXT]);
    assert_eq!(
        outcome.messages[1].tool_call_id.as_deref(),
        Some(outcome.messages[0].tool_calls[0].id.as_str())
    );
    assert!(outcome.stopped.is_none());
}

#[tokio::test]
async fn other_calls_of_the_round_are_not_run() {
    let script = r#"CALL ok__echo {} ;; picture__draw {"prompt":"a fox"}"#;
    let (outcome, _, asked) = run(true, script).await;
    assert_eq!(outcome.picture.as_deref(), Some("a fox"));
    assert_eq!(asked, 1);
    assert_eq!(
        results(&outcome),
        ["Not run: a picture was proposed.", RESULT_TEXT]
    );
}

#[tokio::test]
async fn an_empty_prompt_is_an_error_and_the_loop_goes_on() {
    let script = r#"CALL picture__draw {"prompt":"  "}"#;
    let (outcome, _, asked) = run(true, script).await;
    assert_eq!(outcome.picture, None);
    assert_eq!(asked, 2);
    assert!(
        results(&outcome)[0].starts_with("Error: `prompt` is missing"),
        "{:?}",
        results(&outcome)
    );
    assert!(
        outcome
            .messages
            .last()
            .unwrap()
            .content
            .starts_with("Tool result:")
    );
}

#[tokio::test]
async fn the_writer_returns_the_models_text_or_the_request() {
    let (_, up) = engine().await;
    let prompt = write_prompt(&up, "mock-model", "draw a fox").await;
    assert_eq!(prompt, "Hello from mock engine.");
    // Nothing listens on port 1.
    let down = client("http://127.0.0.1:1");
    let prompt = write_prompt(&down, "mock-model", "draw a fox").await;
    assert_eq!(prompt, "draw a fox");
}
