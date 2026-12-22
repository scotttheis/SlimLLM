//! Requests from servers of both MCP revisions (card 22.08): a 2025-11-25 server sends real
//! requests, a 2026-07-28 one answers `input_required`; both reach the same approval hooks
//! and config switches. A modern server's tool list changes arrive through `listen`.

use std::time::Duration;

use serde_json::{Map, Value, json};
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use slimllm_mcp::client::requests::ElicitAnswer;
use slimllm_mcp::client::{ClientHooks, McpEvent, McpManager, ServerRequest};
use tokio::sync::mpsc::{self, UnboundedReceiver};

const SAMPLING_OFF: &str = "sampling is off for this server in SlimLLM's config";

fn entry(era: &str, extra: &[&str]) -> McpServerEntry {
    let mut args = vec!["--era".to_owned(), era.to_owned()];
    args.extend(extra.iter().map(|a| (*a).to_owned()));
    McpServerEntry {
        name: "ask".into(),
        transport: McpTransport::Stdio,
        command: Some(mock_engine::binaries::mock_mcp().display().to_string()),
        args,
        env: Default::default(),
        cwd: None,
        url: None,
        headers: Default::default(),
        enabled: true,
        tools_allow: None,
        tools_deny: Vec::new(),
        auto_approve: Vec::new(),
        timeout_secs: 20,
        sampling: false,
        elicitation: true,
        roots: Vec::new(),
        log_level: None,
        protocol: Default::default(),
    }
}

/// A front end that accepts every form with `name = Ada` and counts what it was asked.
fn front_end() -> (
    mpsc::UnboundedSender<ServerRequest>,
    tokio::task::JoinHandle<usize>,
) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        let mut seen = 0;
        while let Some(request) = rx.recv().await {
            seen += 1;
            match request {
                ServerRequest::Elicitation { form, respond, .. } => {
                    assert_eq!(form.message, "Who are you?");
                    assert!(form.fields.iter().any(|f| f.name == "name" && f.required));
                    let mut values = Map::new();
                    values.insert("name".into(), json!("Ada"));
                    let _ = respond.send(ElicitAnswer::Accept(values));
                }
                ServerRequest::Sampling { .. } => panic!("sampling is off: never asked"),
            }
        }
        seen
    });
    (tx, task)
}

async fn ask(manager: &McpManager, tool: &str) -> Value {
    let result = manager
        .call_tool(&format!("ask__{tool}"), None)
        .await
        .unwrap();
    let text = result.content[0].as_text().unwrap().text.clone();
    serde_json::from_str(&text).unwrap()
}

/// What the user would read when sampling is refused: a legacy server got the error as
/// its answer and returns it; for a modern one the call itself fails with it.
async fn sampling_refusal(manager: &McpManager) -> String {
    match manager.call_tool("ask__ask_sampling", None).await {
        Ok(result) => {
            let text = result.content[0].as_text().unwrap().text.clone();
            let answer: Value = serde_json::from_str(&text).unwrap();
            answer["message"].as_str().unwrap_or_default().to_owned()
        }
        Err(error) => error.to_string(),
    }
}

async fn asks_in(era: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let mut configured = entry(era, &["--ask-client"]);
    configured.roots = vec![tmp.path().join("my project")];
    let (tx, front) = front_end();
    let hooks = ClientHooks {
        requests: Some(tx),
        chat: None,
    };
    let (manager, _events) = McpManager::start(&[configured], tmp.path().into(), hooks).await;
    let view = manager.servers().await.remove(0);
    let want = if era == "modern" {
        "2026-07-28"
    } else {
        "2025-11-25"
    };
    assert_eq!(view.revision.as_deref(), Some(want), "{era}: {view:?}");

    let answer = ask(&manager, "ask_elicit").await;
    assert_eq!(
        answer,
        json!({"action": "accept", "content": {"name": "Ada"}}),
        "{era}"
    );

    let roots = ask(&manager, "ask_roots").await;
    let uri = roots["roots"][0]["uri"].as_str().unwrap();
    assert!(
        uri.starts_with("file:///") && uri.ends_with("my%20project"),
        "{era}: {roots}"
    );
    assert_eq!(roots["roots"][0]["name"], "my project", "{era}");

    let refusal = sampling_refusal(&manager).await;
    assert!(refusal.contains(SAMPLING_OFF), "{era}: {refusal}");

    manager.shutdown().await;
    drop(manager);
    assert_eq!(front.await.unwrap(), 1, "{era}: asked once, for the form");
}

#[tokio::test]
async fn legacy_server_asks_through_the_hooks() {
    asks_in("legacy").await;
}

#[tokio::test]
async fn modern_server_asks_through_the_hooks() {
    asks_in("modern").await;
}

async fn wait_event(events: &mut UnboundedReceiver<McpEvent>, want: impl Fn(&McpEvent) -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let event = tokio::time::timeout_at(deadline, events.recv())
            .await
            .expect("event in time")
            .expect("channel open");
        if want(&event) {
            return;
        }
    }
}

#[tokio::test]
async fn modern_list_changes_are_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let (manager, mut events) = McpManager::start(
        &[entry("modern", &["--dynamic-tools"])],
        tmp.path().into(),
        ClientHooks::default(),
    )
    .await;
    let names = |tools: Vec<(String, rmcp::model::Tool)>| -> Vec<String> {
        tools.into_iter().map(|(n, _)| n).collect()
    };
    assert!(!names(manager.tools().await).contains(&"ask__extra".to_owned()));
    manager.call_tool("ask__grow", None).await.unwrap();
    wait_event(&mut events, |e| matches!(e, McpEvent::ListsChanged { .. })).await;
    assert!(
        names(manager.tools().await).contains(&"ask__extra".to_owned()),
        "{:?}",
        names(manager.tools().await)
    );
    manager.shutdown().await;
}
