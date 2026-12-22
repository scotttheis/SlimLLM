//! Apps only when needed: the tool loop with a manager that starts no server up front.

use slimllm_core::chat::{ChatClient, ChatRequest, WireMessage};
use slimllm_core::client::ClientSettings;
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use slimllm_mcp::client::McpManager;
use slimllm_mcp::toolloop::{
    Approval, Approver, ChatApprovals, LoopOutcome, PendingCall, ToolLoop,
};

/// Answers from a script; counts how often it was asked.
struct Scripted {
    answers: Vec<Approval>,
    asked: Vec<String>,
}

impl Approver for Scripted {
    async fn approve(&mut self, call: &PendingCall) -> Approval {
        self.asked.push(call.name.clone());
        if self.answers.is_empty() {
            Approval::Once
        } else {
            self.answers.remove(0)
        }
    }
}

struct Setup {
    _tmp: tempfile::TempDir,
    client: ChatClient,
    manager: McpManager,
}

async fn setup(timeout_secs: u64, auto_approve: &[&str]) -> Setup {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    let tmp = tempfile::tempdir().unwrap();
    let logs = tmp.path().join("logs");
    let entry = McpServerEntry {
        name: "ok".into(),
        transport: McpTransport::Stdio,
        command: Some(mock_engine::binaries::mock_mcp().display().to_string()),
        args: Vec::new(),
        env: Default::default(),
        cwd: None,
        url: None,
        headers: Default::default(),
        enabled: true,
        tools_allow: None,
        tools_deny: Vec::new(),
        auto_approve: auto_approve.iter().map(|t| (*t).to_owned()).collect(),
        timeout_secs,
        sampling: false,
        elicitation: true,
        roots: Vec::new(),
        log_level: None,
        protocol: Default::default(),
    };
    let (manager, _events) = McpManager::start_lazy(&[entry], logs, Default::default()).await;
    let client = ChatClient::new(&ClientSettings {
        base_url: url,
        api_key: None,
        model: None,
    })
    .unwrap();
    Setup {
        _tmp: tmp,
        client,
        manager,
    }
}

use std::collections::HashSet;

use slimllm_mcp::client::ServerStatus;

async fn status(setup: &Setup) -> ServerStatus {
    setup.manager.servers().await[0].status.clone()
}

async fn run(
    setup: &Setup,
    script: &str,
    approver: &mut Scripted,
    off: &HashSet<String>,
) -> LoopOutcome {
    let request = ChatRequest {
        model: Some("mock-model".into()),
        messages: vec![WireMessage::new("user", script)],
        ..ChatRequest::default()
    };
    let tool_loop = ToolLoop {
        window: None,
        client: &setup.client,
        manager: &setup.manager,
        max_tool_rounds: 8,
        enabled: None,
        web: None,
        computer: None,
        picture: false,
        disabled: Some(off),
    };
    tool_loop
        .run(
            request,
            &mut ChatApprovals::default(),
            approver,
            &mut |_| {},
        )
        .await
        .unwrap()
}

fn approver(answers: &[Approval]) -> Scripted {
    Scripted {
        answers: answers.to_vec(),
        asked: Vec::new(),
    }
}

fn last_text(outcome: &LoopOutcome) -> &str {
    &outcome.messages.last().unwrap().content
}

const USE_ECHO: &str =
    r#"CALL apps__use_tool {"app":"ok","tool":"echo","arguments":{"text":"hi"}}"#;

#[tokio::test]
async fn an_app_starts_only_when_the_model_asks_and_approval_still_applies() {
    let setup = setup(20, &[]).await;
    assert_eq!(status(&setup).await, ServerStatus::Idle);
    let off = HashSet::new();

    let outcome = run(&setup, "CALL apps__list {}", &mut approver(&[]), &off).await;
    assert!(last_text(&outcome).contains("ok: ready to start"));
    assert_eq!(status(&setup).await, ServerStatus::Idle);

    let mut ask = approver(&[]);
    let script = r#"CALL apps__find_tools {"app":"ok","query":"echo"}"#;
    let outcome = run(&setup, script, &mut ask, &off).await;
    assert!(
        last_text(&outcome).contains("echo"),
        "{}",
        last_text(&outcome)
    );
    assert!(ask.asked.is_empty(), "looking up needs no approval");
    assert_eq!(status(&setup).await, ServerStatus::Ready);

    let mut ask = approver(&[Approval::Deny]);
    let outcome = run(&setup, USE_ECHO, &mut ask, &off).await;
    assert_eq!(ask.asked, ["ok__echo"], "asked about the real tool");
    assert!(last_text(&outcome).contains("denied"));

    let outcome = run(&setup, USE_ECHO, &mut approver(&[]), &off).await;
    assert_eq!(last_text(&outcome), "Tool result: hi");
    setup.manager.shutdown().await;
}

#[tokio::test]
async fn using_a_tool_starts_its_app_and_a_switched_off_tool_stays_off() {
    let setup = setup(20, &["echo"]).await;
    let off = HashSet::from(["ok__echo".to_owned()]);
    let outcome = run(&setup, USE_ECHO, &mut approver(&[]), &off).await;
    assert!(
        last_text(&outcome).contains("switched off"),
        "{}",
        last_text(&outcome)
    );

    let outcome = run(&setup, USE_ECHO, &mut approver(&[]), &HashSet::new()).await;
    assert_eq!(last_text(&outcome), "Tool result: hi");
    assert_eq!(status(&setup).await, ServerStatus::Ready);
    setup.manager.shutdown().await;
}
