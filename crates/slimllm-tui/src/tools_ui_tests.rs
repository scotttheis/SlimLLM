//! Tool calls in the TUI: live blocks, rebuilt turns, approval, MCP screen, save/resume.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use rmcp::model::{JsonObject, Tool};
use slimllm_core::chat::{Finish, ToolCall, ToolFunction, WireMessage};
use slimllm_core::chats::{ChatStore, JsonChatStore};
use slimllm_core::client::ClientSettings;
use slimllm_mcp::client::{ServerStatus, ServerView};
use slimllm_mcp::toolloop::{Approval, ChatApprovals, LoopEvent, LoopOutcome, PendingCall};
use tokio::sync::oneshot;

use crate::app::{Action, App, Reply, Role};

fn app() -> App {
    let mut app = App::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: Some("m".into()),
    });
    app.tools.configured = true;
    app
}

fn key(app: &mut App, code: KeyCode) -> Action {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ctrl(app: &mut App, c: char) -> Action {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
}

fn ask(app: &mut App, question: &str) -> u64 {
    for c in question.chars() {
        key(app, KeyCode::Char(c));
    }
    match key(app, KeyCode::Enter) {
        Action::Send(out) => out.id,
        other => panic!("expected Send, got {other:?}"),
    }
}

fn call(id: &str, name: &str, arguments: &str) -> PendingCall {
    PendingCall {
        id: id.into(),
        name: name.into(),
        arguments: arguments.into(),
    }
}

fn wire_call(id: &str, name: &str, arguments: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        kind: "function".into(),
        function: ToolFunction {
            name: name.into(),
            arguments: arguments.into(),
        },
    }
}

/// The messages the loop returns for one echo call and a final answer.
fn outcome() -> LoopOutcome {
    let mut turn = WireMessage::new("assistant", "");
    turn.tool_calls = vec![wire_call("c1", "srv__echo", r#"{"text":"hi"}"#)];
    let mut result = WireMessage::new("tool", "hi");
    result.tool_call_id = Some("c1".into());
    LoopOutcome {
        compacted: None,
        messages: vec![turn, result, WireMessage::new("assistant", "It said hi.")],
        finish: Finish::default(),
        stopped: None,
        picture: None,
    }
}

fn screen(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| crate::ui::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn live_blocks_then_the_turn_is_rebuilt_as_sent() {
    let mut app = app();
    let id = ask(&mut app, "echo hi");
    app.on_reply(
        id,
        Reply::Loop(LoopEvent::CallStarted(call(
            "c1",
            "srv__echo",
            r#"{"text":"hi"}"#,
        ))),
    );
    app.on_reply(
        0,
        Reply::Progress {
            progress: 1.0,
            total: Some(2.0),
            message: Some("half".into()),
        },
    );
    let text = screen(&app, 100, 20);
    assert!(
        text.contains("srv__echo running...") && text.contains("progress: half (1/2)"),
        "{text}"
    );
    app.on_reply(
        id,
        Reply::Loop(LoopEvent::CallFinished {
            call: call("c1", "srv__echo", r#"{"text":"hi"}"#),
            text: "hi".into(),
            is_error: false,
            elapsed: Duration::from_millis(1500),
        }),
    );
    app.on_reply(id, Reply::Loop(LoopEvent::Content("It said hi.".into())));
    app.on_reply(id, Reply::LoopDone(outcome(), ChatApprovals::default()));
    assert!(app.streaming.is_none() && app.dirty);

    let roles: Vec<Role> = app.lines.iter().skip(1).map(|l| l.role).collect();
    assert_eq!(
        roles,
        [Role::User, Role::Assistant, Role::Tool, Role::Assistant]
    );
    let block = app.lines[3].tool.as_ref().unwrap();
    assert_eq!(
        (block.name.as_str(), block.result.as_deref()),
        ("srv__echo", Some("hi"))
    );

    // The next question sends the whole tool turn back in OpenAI shape.
    let history = app.history();
    let roles: Vec<&str> = history.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "tool", "assistant"]);
    assert_eq!(history[1].tool_calls[0].id, "c1");
    assert_eq!(history[2].tool_call_id.as_deref(), Some("c1"));

    // Collapsed: one line plus a preview; Ctrl-E shows the arguments.
    let text = screen(&app, 100, 20);
    assert!(
        text.contains("srv__echo done") && !text.contains("arguments:"),
        "{text}"
    );
    ctrl(&mut app, 'e');
    let text = screen(&app, 100, 20);
    assert!(text.contains(r#"arguments: {"text":"hi"}"#), "{text}");
}

#[test]
fn tool_turns_save_and_resume() {
    let tmp = tempfile::tempdir().unwrap();
    let store = JsonChatStore::new(tmp.path());
    let mut app = app();
    let id = ask(&mut app, "echo hi");
    app.on_reply(id, Reply::LoopDone(outcome(), ChatApprovals::default()));
    let mut chat = app.take_save().unwrap();
    store.save(&mut chat).unwrap();
    let saved = store.load(&chat.id).unwrap();
    let roles: Vec<&str> = saved.messages.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "tool", "assistant"]);
    assert_eq!(saved.messages[1].tool_calls[0].function.name, "srv__echo");

    let mut resumed = self::app();
    resumed.open_chat(saved);
    let block = resumed.lines.iter().find_map(|l| l.tool.as_ref()).unwrap();
    assert_eq!(block.name, "srv__echo");
    assert_eq!(block.arguments, r#"{"text":"hi"}"#);
    assert_eq!(resumed.history(), app.history());
}

#[test]
fn approval_modal_answers_the_loop() {
    let mut app = app();
    let id = ask(&mut app, "q");
    let (respond, answer) = oneshot::channel();
    app.on_reply(
        id,
        Reply::Approve(call("c1", "srv__add", r#"{"a":1,"b":2}"#), respond),
    );
    let text = screen(&app, 100, 24);
    assert!(
        text.contains("Run this tool?") && text.contains("srv__add"),
        "{text}"
    );
    assert!(
        text.contains("\"a\": 1"),
        "arguments pretty-printed: {text}"
    );
    // Typing goes nowhere while the question is open.
    key(&mut app, KeyCode::Char('x'));
    assert!(app.tools.approval.is_some());
    key(&mut app, KeyCode::Char('a'));
    assert!(app.tools.approval.is_none());
    assert_eq!(answer.blocking_recv().unwrap(), Approval::AlwaysThisChat);

    let (respond, answer) = oneshot::channel();
    app.on_reply(id, Reply::Approve(call("c2", "srv__add", "{}"), respond));
    key(&mut app, KeyCode::Esc);
    assert_eq!(answer.blocking_recv().unwrap(), Approval::Deny);

    // Cancelling the answer while asking drops the question (the loop reads "deny") and
    // removes the unfinished tool turn; the question goes back into the input box.
    let (respond, answer) = oneshot::channel();
    app.on_reply(
        id,
        Reply::Loop(LoopEvent::CallStarted(call("c3", "srv__add", "{}"))),
    );
    app.on_reply(id, Reply::Approve(call("c4", "srv__add", "{}"), respond));
    app.tools.approval = None; // the user pressed Ctrl-C: `cancel()` drops it the same way
    app.cancel();
    assert!(answer.blocking_recv().is_err());
    assert_eq!(app.input, "q");
    assert!(
        !app.lines
            .iter()
            .any(|l| l.role == Role::Tool || l.role == Role::User)
    );
}

#[test]
fn mcp_screen_switches_tools_for_the_chat() {
    let mut app = app();
    assert!(matches!(ctrl(&mut app, 't'), Action::FetchMcp));
    let schema = std::sync::Arc::new(JsonObject::new());
    app.on_reply(
        0,
        Reply::Mcp(vec![
            ServerView {
                name: "srv".into(),
                status: ServerStatus::Ready,
                revision: None,
                tools: vec![
                    Tool::new("echo", "Returns its text", schema.clone()),
                    Tool::new("add", "Adds", schema),
                ],
                resources: Vec::new(),
                templates: Vec::new(),
                prompts: Vec::new(),
                restarts: 0,
            },
            ServerView {
                name: "bad".into(),
                status: ServerStatus::Failed("cannot start 'x'".into()),
                revision: None,
                tools: Vec::new(),
                resources: Vec::new(),
                templates: Vec::new(),
                prompts: Vec::new(),
                restarts: 1,
            },
        ]),
    );
    let text = screen(&app, 110, 24);
    assert!(
        text.contains("[x] srv__echo") && text.contains("[x] srv__add"),
        "{text}"
    );
    assert!(
        text.contains("failed: cannot start 'x' (restarted 1x)"),
        "{text}"
    );
    assert!(text.contains("mcp 1/2 ok, 2 tools"), "status bar: {text}");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(screen(&app, 110, 24).contains("[ ] srv__add"));
    key(&mut app, KeyCode::Esc);
    assert!(app.tools.screen.is_none());
    for c in "go".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    let Action::Send(out) = key(&mut app, KeyCode::Enter) else {
        panic!("expected Send")
    };
    assert!(out.disabled_tools.contains("srv__add") && out.disabled_tools.len() == 1);
    // A new chat starts with every tool on again.
    app.streaming = None;
    app.start_new_chat();
    assert!(app.tools.disabled.is_empty());
}
