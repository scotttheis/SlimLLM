//! MCP tools against the mock engine (scripted tool calls) and the `mock-mcp` server.

use std::sync::Arc;
use std::time::Duration;

use slimllm_core::chats::ChatStore;
use slimllm_core::client::ClientSettings;
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use slimllm_mcp::toolloop::Approval;
use tokio::runtime::Handle;

use crate::backend::Backend;
use crate::backend::tests::{ask, memory_store, until};
use crate::backend_mcp::McpSetup;
use crate::state::{Action, GuiState, Role};

pub(crate) fn entry(name: &str, args: &[&str]) -> McpServerEntry {
    McpServerEntry {
        name: name.into(),
        transport: McpTransport::Stdio,
        command: Some(mock_engine::binaries::mock_mcp().display().to_string()),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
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

/// Mock engine + `mock-mcp` servers (started and ready).
pub(crate) async fn setup(
    entries: Vec<McpServerEntry>,
    store: Box<dyn ChatStore>,
) -> (GuiState, Backend, tempfile::TempDir) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    let settings = ClientSettings {
        base_url: url,
        api_key: None,
        model: Some("mock-model".into()),
    };
    let mut backend = Backend::new(Handle::current(), &settings, Arc::new(|| {}), store).unwrap();
    let mut state = GuiState::new(settings);
    let tmp = tempfile::tempdir().unwrap();
    let mcp = McpSetup {
        entries,
        logs_dir: tmp.path().to_path_buf(),
        max_tool_rounds: 8,
    };
    backend.start_mcp(&mut state, &mcp);
    assert!(state.tools.configured);
    backend.wait_mcp().await;
    until(&mut state, &mut backend, |s| s.tools.started).await;
    (state, backend, tmp)
}

/// Answers each approval with the next scripted answer until the answer is done.
pub(crate) async fn answer_all(
    state: &mut GuiState,
    backend: &mut Backend,
    answers: &[Approval],
) -> usize {
    let mut asked = 0;
    let wait = async {
        while state.streaming.is_some() {
            if state.tools.approval.is_some() {
                let answer = answers.get(asked).copied().unwrap_or(Approval::Deny);
                asked += 1;
                state.answer_approval(answer);
                continue;
            }
            assert!(backend.next(state).await);
        }
    };
    tokio::time::timeout(Duration::from_secs(20), wait)
        .await
        .unwrap();
    asked
}

fn tool_lines(state: &GuiState) -> Vec<&crate::state::ToolBlock> {
    state.lines.iter().filter_map(|l| l.tool.as_ref()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_call_runs_and_the_answer_uses_it() {
    let (mut state, mut backend, _tmp) = setup(vec![entry("mock", &[])], memory_store()).await;
    assert!(
        state.status_text().contains("MCP 1 ok"),
        "{}",
        state.status_text()
    );
    ask(
        &mut state,
        &mut backend,
        r#"CALL mock__echo {"text":"hi there"}"#,
    );
    let asked = answer_all(&mut state, &mut backend, &[Approval::Once]).await;
    assert_eq!(asked, 1);
    let blocks = tool_lines(&state);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].name, "mock__echo");
    assert!(blocks[0].result.as_deref().unwrap().contains("hi there"));
    assert!(blocks[0].elapsed.is_some(), "the call time is kept");
    let last = state.lines.last().unwrap();
    assert_eq!(last.role, Role::Assistant);
    assert!(last.text.starts_with("Tool result: "), "{}", last.text);
    // The history pairs the call with its result.
    let history = state.history();
    let call_id = &history[1].tool_calls[0].id;
    assert_eq!(history[2].tool_call_id.as_ref(), Some(call_id));

    // "Once" asks again next time.
    ask(
        &mut state,
        &mut backend,
        r#"CALL mock__echo {"text":"again"}"#,
    );
    assert_eq!(
        answer_all(&mut state, &mut backend, &[Approval::Once]).await,
        1
    );
    backend.shutdown_mcp_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deny_always_and_switched_off_tools() {
    let (mut state, mut backend, _tmp) = setup(vec![entry("mock", &[])], memory_store()).await;
    ask(&mut state, &mut backend, r#"CALL mock__echo {"text":"no"}"#);
    answer_all(&mut state, &mut backend, &[Approval::Deny]).await;
    let blocks = tool_lines(&state);
    assert!(
        blocks[0].is_error,
        "a denied call is an error result for the model"
    );
    assert!(
        state
            .lines
            .last()
            .unwrap()
            .text
            .starts_with("Tool result: ")
    );

    // The chat stays usable; "always" stops the questions for this chat.
    ask(&mut state, &mut backend, r#"CALL mock__echo {"text":"a"}"#);
    assert_eq!(
        answer_all(&mut state, &mut backend, &[Approval::AlwaysThisChat]).await,
        1
    );
    ask(&mut state, &mut backend, r#"CALL mock__echo {"text":"b"}"#);
    assert_eq!(
        answer_all(&mut state, &mut backend, &[]).await,
        0,
        "not asked again"
    );
    assert!(!tool_lines(&state).last().unwrap().is_error);

    // A tool switched off for the chat is refused even if the model names it.
    state.tools.toggle("mock__echo");
    assert!(state.status_text().contains("tools"));
    ask(&mut state, &mut backend, r#"CALL mock__echo {"text":"c"}"#);
    assert_eq!(answer_all(&mut state, &mut backend, &[]).await, 0);
    let last = tool_lines(&state).into_iter().last().unwrap().clone();
    assert!(last.is_error, "{last:?}");

    // A new chat forgets "always" and the switches.
    let new = state.new_chat().unwrap();
    backend.perform(&mut state, new);
    assert!(state.tools.disabled.is_empty());
    ask(&mut state, &mut backend, r#"CALL mock__echo {"text":"d"}"#);
    assert_eq!(
        answer_all(&mut state, &mut backend, &[Approval::Once]).await,
        1
    );
    backend.shutdown_mcp_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn progress_shows_in_the_running_block_and_stop_removes_the_turn() {
    let (mut state, mut backend, _tmp) = setup(vec![entry("mock", &[])], memory_store()).await;
    ask(
        &mut state,
        &mut backend,
        r#"CALL mock__slow {"seconds":10}"#,
    );
    until(&mut state, &mut backend, |s| s.tools.approval.is_some()).await;
    state.answer_approval(Approval::Once);
    until(&mut state, &mut backend, |s| {
        tool_lines(s).first().is_some_and(|b| b.progress.is_some())
    })
    .await;
    let progress = tool_lines(&state)[0].progress.clone().unwrap();
    assert!(progress.contains("step"), "{progress}");
    // Stop while the tool runs: the unfinished turn is removed, the question comes back.
    let stop = state.stop().unwrap();
    backend.perform(&mut state, stop);
    assert!(tool_lines(&state).is_empty());
    assert_eq!(state.input, r#"CALL mock__slow {"seconds":10}"#);
    assert!(state.history().is_empty());
    backend.shutdown_mcp_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_while_asking_denies_and_a_resumed_chat_replays_tool_turns() {
    let (mut state, mut backend, _tmp) = setup(vec![entry("mock", &[])], memory_store()).await;
    ask(&mut state, &mut backend, r#"CALL mock__echo {"text":"x"}"#);
    until(&mut state, &mut backend, |s| s.tools.approval.is_some()).await;
    let stop = state.stop().unwrap();
    backend.perform(&mut state, stop);
    assert!(state.tools.approval.is_none());
    assert_eq!(state.input, r#"CALL mock__echo {"text":"x"}"#);

    // A finished tool turn is saved and replays with its results paired.
    ask(&mut state, &mut backend, r#"CALL mock__add {"a":2,"b":3}"#);
    answer_all(&mut state, &mut backend, &[Approval::Once]).await;
    let sent = state.history();
    backend.save(&mut state);
    let id = state.chat.id.clone();
    let new = state.new_chat().unwrap();
    backend.perform(&mut state, new);
    let open = state.open(&id).unwrap();
    backend.perform(&mut state, open);
    assert_eq!(state.history(), sent);
    // ...and the model accepts it: the next question gets an answer.
    ask(&mut state, &mut backend, "COUNT");
    answer_all(&mut state, &mut backend, &[]).await;
    assert_eq!(state.lines.last().unwrap().role, Role::Assistant);
    backend.shutdown_mcp_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_fails_to_start_is_shown_and_the_chat_works() {
    let entries = vec![entry("mock", &[]), entry("broken", &["--fail-start"])];
    let (mut state, mut backend, _tmp) = setup(entries, memory_store()).await;
    assert!(
        state.status_text().contains("1 failed"),
        "{}",
        state.status_text()
    );
    backend.perform(&mut state, Action::FetchMcp);
    until(&mut state, &mut backend, |s| s.tools.servers.len() == 2).await;
    ask(&mut state, &mut backend, "hello");
    answer_all(&mut state, &mut backend, &[]).await;
    assert!(!state.lines.last().unwrap().text.is_empty());
    backend.shutdown_mcp_async().await;
}
