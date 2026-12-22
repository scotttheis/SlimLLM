//! Requests from MCP servers (task 6.10) with `mock-mcp --ask-client`: sampling answered by
//! the mock engine, elicitation, roots and the logging level, each switchable per server.

use serde_json::{Map, Value, json};
use slimllm_core::client::ClientSettings;
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use slimllm_mcp::client::requests::{ElicitAnswer, SamplingAnswer};
use slimllm_mcp::client::{ClientHooks, McpManager, ServerRequest};
use tokio::sync::mpsc;

fn entry() -> McpServerEntry {
    McpServerEntry {
        name: "ask".into(),
        transport: McpTransport::Stdio,
        command: Some(mock_engine::binaries::mock_mcp().display().to_string()),
        args: vec!["--ask-client".into()],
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

async fn engine() -> ClientSettings {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    ClientSettings {
        base_url: url,
        api_key: None,
        model: None,
    }
}

/// A front end that answers every request the same way and counts them.
fn front_end(
    sampling: SamplingAnswer,
    elicit: ElicitAnswer,
) -> (
    mpsc::UnboundedSender<ServerRequest>,
    tokio::task::JoinHandle<usize>,
) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        let mut seen = 0;
        while let Some(request) = rx.recv().await {
            seen += 1;
            match request {
                ServerRequest::Sampling {
                    request, respond, ..
                } => {
                    assert_eq!(request.system.as_deref(), Some("Be brief."));
                    assert_eq!(request.messages, [("user".to_owned(), "Say hi".to_owned())]);
                    assert_eq!(request.hints, ["model-2"]);
                    let _ = respond.send(sampling.clone());
                }
                ServerRequest::Elicitation { form, respond, .. } => {
                    assert_eq!(form.message, "Who are you?");
                    assert!(form.fields.iter().any(|f| f.name == "name" && f.required));
                    let _ = respond.send(elicit.clone());
                }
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

#[tokio::test]
async fn sampling_uses_a_hinted_local_model_after_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let mut on = entry();
    on.sampling = true;
    let mut accept = Map::new();
    accept.insert("name".into(), json!("Ada"));
    let (tx, front) = front_end(
        SamplingAnswer::Approve { model: None },
        ElicitAnswer::Accept(accept),
    );
    let hooks = ClientHooks {
        requests: Some(tx),
        chat: Some(engine().await),
    };
    let (manager, _events) = McpManager::start(&[on], tmp.path().into(), hooks).await;

    let answer = ask(&manager, "ask_sampling").await;
    // "model-2" matched the local "mock-model-2".
    assert_eq!(answer["model"], "mock-model-2", "{answer}");
    assert_eq!(
        answer["content"]["text"], "Hello from mock engine.",
        "{answer}"
    );
    assert_eq!(answer["role"], "assistant");

    let answer = ask(&manager, "ask_elicit").await;
    assert_eq!(
        answer,
        json!({"action": "accept", "content": {"name": "Ada"}})
    );
    manager.shutdown().await;
    drop(manager);
    assert_eq!(front.await.unwrap(), 2);
}

#[tokio::test]
async fn refused_when_off_denied_or_nobody_can_answer() {
    let tmp = tempfile::tempdir().unwrap();
    // Sampling off (the default): refused without asking the user.
    let (tx, front) = front_end(SamplingAnswer::Deny, ElicitAnswer::Decline);
    let hooks = ClientHooks {
        requests: Some(tx.clone()),
        chat: Some(engine().await),
    };
    let (manager, _events) = McpManager::start(&[entry()], tmp.path().into(), hooks).await;
    let answer = ask(&manager, "ask_sampling").await;
    assert!(answer["code"].is_number(), "an error: {answer}");
    assert_eq!(ask(&manager, "ask_elicit").await["action"], "decline");
    manager.shutdown().await;
    drop(manager);

    // Sampling on, but the user denies it.
    let mut on = entry();
    on.sampling = true;
    let hooks = ClientHooks {
        requests: Some(tx),
        chat: Some(engine().await),
    };
    let (manager, _events) = McpManager::start(&[on.clone()], tmp.path().into(), hooks).await;
    let answer = ask(&manager, "ask_sampling").await;
    assert!(
        answer["message"].as_str().unwrap().contains("declined"),
        "{answer}"
    );
    manager.shutdown().await;
    drop(manager);
    assert_eq!(
        front.await.unwrap(),
        2,
        "asked: elicitation once, sampling once"
    );

    // No front end (like `slimllm chat`): elicitation is declined, sampling refused.
    let (manager, _events) =
        McpManager::start(&[on], tmp.path().into(), ClientHooks::default()).await;
    assert_eq!(ask(&manager, "ask_elicit").await["action"], "decline");
    assert!(ask(&manager, "ask_sampling").await["code"].is_number());
    manager.shutdown().await;
}

#[tokio::test]
async fn roots_and_log_level_come_from_the_config() {
    let tmp = tempfile::tempdir().unwrap();
    let mut configured = entry();
    configured.roots = vec![tmp.path().join("my project")];
    configured.log_level = Some("warning".into());
    let (manager, _events) =
        McpManager::start(&[configured], tmp.path().into(), ClientHooks::default()).await;
    let roots = ask(&manager, "ask_roots").await;
    let uri = roots["roots"][0]["uri"].as_str().unwrap();
    assert!(
        uri.starts_with("file:///") && uri.ends_with("my%20project"),
        "{roots}"
    );
    assert_eq!(roots["roots"][0]["name"], "my project");
    assert_eq!(ask(&manager, "log_level").await["level"], "warning");
    manager.shutdown().await;
}
