//! The tool-call loop with the mock engine (scripted tool calls) and `mock-mcp`.

use std::path::PathBuf;
use std::time::Duration;

use slimllm_core::chat::{ChatClient, ChatRequest, WireMessage};
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::RouterClient;
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use slimllm_mcp::client::McpManager;
use slimllm_mcp::toolloop::{
    Approval, Approver, ChatApprovals, LoopEvent, LoopOutcome, PendingCall, ToolLoop, Window,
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
    logs: PathBuf,
    url: String,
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
    let (manager, _events) = McpManager::start(&[entry], logs.clone(), Default::default()).await;
    let client = ChatClient::new(&ClientSettings {
        base_url: url.clone(),
        api_key: None,
        model: None,
    })
    .unwrap();
    Setup {
        _tmp: tmp,
        logs,
        url,
        client,
        manager,
    }
}

async fn run(
    setup: &Setup,
    script: &str,
    approver: &mut Scripted,
    max_rounds: usize,
) -> (LoopOutcome, Vec<LoopEvent>) {
    let request = ChatRequest {
        model: Some("mock-model".into()),
        messages: vec![WireMessage::new("user", script)],
        ..ChatRequest::default()
    };
    let tool_loop = ToolLoop {
        window: None,
        client: &setup.client,
        manager: &setup.manager,
        max_tool_rounds: max_rounds,
        enabled: None,
        web: None,
        computer: None,
        picture: false,
        disabled: None,
    };
    let mut events = Vec::new();
    let mut approvals = ChatApprovals::default();
    let outcome = tool_loop
        .run(request, &mut approvals, approver, &mut |e| events.push(e))
        .await
        .unwrap();
    (outcome, events)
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

#[tokio::test]
async fn one_call_two_rounds_and_parallel_calls() {
    let setup = setup(20, &["echo"]).await;
    let mut ask = approver(&[]);
    let (outcome, events) = run(&setup, r#"CALL ok__echo {"text":"hi"}"#, &mut ask, 8).await;
    assert_eq!(last_text(&outcome), "Tool result: hi");
    // assistant tool-call turn, tool result, final answer.
    let roles: Vec<&str> = outcome.messages.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(roles, ["assistant", "tool", "assistant"]);
    assert_eq!(outcome.messages[0].tool_calls[0].function.name, "ok__echo");
    assert_eq!(
        outcome.messages[1].tool_call_id.as_deref(),
        Some("call_0_0")
    );
    assert!(ask.asked.is_empty(), "echo is auto-approved");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, LoopEvent::CallStarted(c) if c.name == "ok__echo"))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, LoopEvent::Content(t) if t.contains("Tool result")))
    );

    let script = "CALL ok__echo {\"text\":\"one\"}\nCALL ok__add {\"a\":2,\"b\":3}";
    let (outcome, _) = run(&setup, script, &mut ask, 8).await;
    assert_eq!(last_text(&outcome), "Tool result: 5");
    assert_eq!(ask.asked, ["ok__add"], "add needs approval");

    let script = r#"CALL ok__echo {"text":"x"} ;; ok__add {"a":1,"b":1}"#;
    let (outcome, _) = run(&setup, script, &mut approver(&[]), 8).await;
    assert_eq!(outcome.messages[0].tool_calls.len(), 2);
    assert_eq!(last_text(&outcome), "Tool result: x | 2");
    setup.manager.shutdown().await;
}

#[tokio::test]
async fn denial_always_errors_and_timeouts_go_back_to_the_model() {
    // 5 s, not 1: the limit also covers starting mock-mcp, which took over 1 s under load (15.3).
    let setup = setup(5, &[]).await;
    let mut ask = approver(&[Approval::Deny]);
    let (outcome, events) = run(&setup, r#"CALL ok__echo {"text":"hi"}"#, &mut ask, 8).await;
    assert_eq!(
        last_text(&outcome),
        "Tool result: Error: the user denied this tool call."
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, LoopEvent::CallStarted(_)))
    );

    // "Always this chat": asked once for two calls of the same tool.
    let mut ask = approver(&[Approval::AlwaysThisChat]);
    let script = "CALL ok__echo {\"text\":\"a\"}\nCALL ok__echo {\"text\":\"b\"}";
    let (outcome, _) = run(&setup, script, &mut ask, 8).await;
    assert_eq!(last_text(&outcome), "Tool result: b");
    assert_eq!(ask.asked.len(), 1);

    let (outcome, _) = run(&setup, "CALL ok__fail {}", &mut approver(&[]), 8).await;
    assert_eq!(
        last_text(&outcome),
        "Tool result: Error: fail: this tool always fails"
    );

    let (outcome, _) = run(
        &setup,
        r#"CALL ok__slow {"seconds":60}"#,
        &mut approver(&[]),
        8,
    )
    .await;
    assert_eq!(
        last_text(&outcome),
        "Tool result: Error: the tool did not answer within 5 s"
    );

    let (outcome, _) = run(&setup, "CALL ok__nope {}", &mut approver(&[]), 8).await;
    assert!(
        last_text(&outcome).contains("no MCP tool named 'ok__nope'"),
        "{}",
        last_text(&outcome)
    );
    setup.manager.shutdown().await;
}

#[tokio::test]
async fn round_limit_and_malformed_arguments_stop_the_loop() {
    let setup = setup(20, &["echo"]).await;
    let (outcome, events) = run(
        &setup,
        r#"LOOP ok__echo {"text":"again"}"#,
        &mut approver(&[]),
        3,
    )
    .await;
    let calls = events
        .iter()
        .filter(|e| matches!(e, LoopEvent::CallStarted(_)))
        .count();
    assert_eq!(calls, 3);
    assert!(
        outcome
            .stopped
            .as_deref()
            .unwrap()
            .contains("3 tool rounds")
    );

    // Malformed once: the parse error goes back and the model can recover.
    let (outcome, _) = run(&setup, "CALL ok__echo {bad", &mut approver(&[]), 8).await;
    assert!(outcome.stopped.is_none());
    assert!(
        last_text(&outcome).contains("not valid JSON"),
        "{}",
        last_text(&outcome)
    );
    // Malformed twice: stop.
    let (outcome, _) = run(
        &setup,
        "CALL ok__echo {bad\nCALL ok__echo {worse",
        &mut approver(&[]),
        8,
    )
    .await;
    assert!(
        outcome
            .stopped
            .as_deref()
            .unwrap()
            .contains("invalid tool arguments again")
    );
    // Every tool call in the stored turns has a result (a saved chat stays sendable).
    let called: Vec<&str> = outcome
        .messages
        .iter()
        .flat_map(|m| m.tool_calls.iter().map(|c| c.id.as_str()))
        .collect();
    let answered: Vec<&str> = outcome
        .messages
        .iter()
        .filter_map(|m| m.tool_call_id.as_deref())
        .collect();
    assert!(!called.is_empty());
    assert_eq!(called, answered);
    setup.manager.shutdown().await;
}

#[tokio::test]
async fn a_tool_switched_off_for_the_chat_is_refused() {
    let setup = setup(20, &["echo"]).await;
    let request = ChatRequest {
        model: Some("mock-model".into()),
        messages: vec![WireMessage::new("user", r#"CALL ok__echo {"text":"hi"}"#)],
        ..ChatRequest::default()
    };
    // Only `add` is on; the model names `echo` anyway (auto-approved, so only the
    // switch can stop it).
    let enabled: std::collections::HashSet<String> = ["ok__add".to_owned()].into();
    let tool_loop = ToolLoop {
        window: None,
        client: &setup.client,
        manager: &setup.manager,
        max_tool_rounds: 8,
        enabled: Some(&enabled),
        web: None,
        computer: None,
        picture: false,
        disabled: None,
    };
    let mut events = Vec::new();
    let outcome = tool_loop
        .run(
            request,
            &mut ChatApprovals::default(),
            &mut approver(&[]),
            &mut |e| events.push(e),
        )
        .await
        .unwrap();
    assert!(
        last_text(&outcome).contains("switched off for this chat"),
        "{}",
        last_text(&outcome)
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, LoopEvent::CallStarted(_)))
    );
    setup.manager.shutdown().await;
}

#[tokio::test]
async fn cancelling_stops_the_running_tool() {
    let setup = setup(30, &["slow"]).await;
    let tool_loop = ToolLoop {
        window: None,
        client: &setup.client,
        manager: &setup.manager,
        max_tool_rounds: 8,
        enabled: None,
        web: None,
        computer: None,
        picture: false,
        disabled: None,
    };
    let request = ChatRequest {
        model: Some("mock-model".into()),
        messages: vec![WireMessage::new("user", r#"CALL ok__slow {"seconds":10}"#)],
        ..ChatRequest::default()
    };
    let mut approvals = ChatApprovals::default();
    let mut ask = approver(&[]);
    let mut events = Vec::new();
    let mut sink = |e| events.push(e);
    let run = tool_loop.run(request, &mut approvals, &mut ask, &mut sink);
    // Dropping the future is how a front end cancels.
    assert!(
        tokio::time::timeout(Duration::from_millis(800), run)
            .await
            .is_err()
    );
    let mut cancelled = false;
    for _ in 0..30 {
        let log = std::fs::read_to_string(setup.logs.join("mcp-ok.log")).unwrap_or_default();
        if log.contains("cancelled request") {
            cancelled = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(cancelled, "mock-mcp was told to cancel");
    setup.manager.shutdown().await;
}

#[tokio::test]
async fn full_access_tools_run_without_asking_and_only_when_switched_on() {
    use slimllm_mcp::computer::ComputerTools;

    let setup = setup(20, &[]).await;
    let dir = tempfile::tempdir().unwrap();
    let computer = ComputerTools::new(dir.path());
    let script = r#"CALL computer__write_file {"path":"made.txt","content":"hi"}"#;
    for on in [false, true] {
        let request = ChatRequest {
            model: Some("mock-model".into()),
            messages: vec![WireMessage::new("user", script)],
            ..ChatRequest::default()
        };
        let tool_loop = ToolLoop {
            window: None,
            client: &setup.client,
            manager: &setup.manager,
            max_tool_rounds: 4,
            enabled: None,
            web: None,
            computer: on.then_some(&computer),
            picture: false,
            disabled: None,
        };
        let mut ask = approver(&[Approval::Deny]);
        tool_loop
            .run(
                request,
                &mut ChatApprovals::default(),
                &mut ask,
                &mut |_| {},
            )
            .await
            .unwrap();
        assert!(ask.asked.is_empty());
        assert_eq!(dir.path().join("made.txt").exists(), on);
    }
}

#[tokio::test]
async fn a_nearly_full_context_is_summarized_and_the_work_goes_on() {
    let setup = setup(20, &["echo"]).await;
    let script = r#"CALL ok__echo {"text":"hi"}"#;
    let request = ChatRequest {
        model: Some("mock-model".into()),
        messages: vec![
            WireMessage::new("user", "first job"),
            WireMessage::new("assistant", "long work ".repeat(200)),
            WireMessage::new("user", script),
        ],
        ..ChatRequest::default()
    };
    for (used, expected) in [(5_000, false), (9_500, true)] {
        let tool_loop = ToolLoop {
            window: Some(Window {
                size: 10_000,
                used: Some(used),
            }),
            client: &setup.client,
            manager: &setup.manager,
            max_tool_rounds: 4,
            enabled: None,
            web: None,
            computer: None,
            picture: false,
            disabled: None,
        };
        let outcome = tool_loop
            .run(
                request.clone(),
                &mut ChatApprovals::default(),
                &mut approver(&[]),
                &mut |_| {},
            )
            .await
            .unwrap();
        assert_eq!(last_text(&outcome), "Tool result: hi");
        assert_eq!(outcome.compacted.is_some(), expected);
        if let Some(chat) = outcome.compacted {
            assert!(chat[0].content.contains("summarized to free context"));
            assert!(chat.iter().any(|m| m.content == script));
            assert_eq!(chat.last(), outcome.messages.last());
        }
    }
}

/// The model was not loaded when the message went out, so no window was passed in: the
/// size is read from the engine during the turn and a full context is still summarized.
#[tokio::test]
async fn an_unknown_context_size_is_read_during_the_turn() {
    let setup = setup(20, &["echo"]).await;
    let router = RouterClient::new(setup.url.clone(), None).unwrap();
    // Loading what the router already has is not an error.
    router.load("mock-model").await.unwrap();
    let script = r#"CALL ok__echo {"text":"hi"}"#;
    let request = ChatRequest {
        model: Some("mock-model".into()),
        messages: vec![
            WireMessage::new("user", "first job"),
            WireMessage::new("assistant", "long work ".repeat(2_000)),
            WireMessage::new("user", script),
        ],
        ..ChatRequest::default()
    };
    for (router, expected) in [(None, false), (Some(&router), true)] {
        let tool_loop = ToolLoop {
            window: None,
            client: &setup.client,
            manager: &setup.manager,
            max_tool_rounds: 4,
            enabled: None,
            web: None,
            computer: None,
            picture: false,
            disabled: None,
        };
        let outcome = tool_loop
            .run_measuring(
                router,
                request.clone(),
                &mut ChatApprovals::default(),
                &mut approver(&[]),
                &mut |_| {},
            )
            .await
            .unwrap();
        assert_eq!(last_text(&outcome), "Tool result: hi");
        assert_eq!(outcome.compacted.is_some(), expected);
    }
    setup.manager.shutdown().await;
}
