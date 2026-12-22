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
use crate::state::{GuiState, Role};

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
    // Apps are offered only in the Assistant tab while its button is lit.
    state.select_tool(crate::state::Tool::Assistant);
    state.switches.assistant = true;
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
async fn the_assistant_uses_an_app_without_asking() {
    let (mut state, mut backend, _tmp) = setup(vec![entry("mock", &[])], memory_store()).await;
    ask(
        &mut state,
        &mut backend,
        r#"CALL mock__echo {"text":"hi there"}"#,
    );
    assert_eq!(answer_all(&mut state, &mut backend, &[]).await, 0);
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
    backend.shutdown_mcp_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_assistant_no_app_runs() {
    let (mut state, mut backend, _tmp) = setup(vec![entry("mock", &[])], memory_store()).await;
    state.switches.assistant = false;
    ask(&mut state, &mut backend, r#"CALL mock__echo {"text":"no"}"#);
    answer_all(&mut state, &mut backend, &[]).await;
    assert!(tool_lines(&state).is_empty());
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
async fn a_resumed_chat_replays_tool_turns() {
    let (mut state, mut backend, _tmp) = setup(vec![entry("mock", &[])], memory_store()).await;
    ask(&mut state, &mut backend, r#"CALL mock__add {"a":2,"b":3}"#);
    answer_all(&mut state, &mut backend, &[]).await;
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
async fn a_server_that_fails_to_start_does_not_stop_the_chat() {
    let entries = vec![entry("mock", &[]), entry("broken", &["--fail-start"])];
    let (mut state, mut backend, _tmp) = setup(entries, memory_store()).await;
    ask(&mut state, &mut backend, "hello");
    answer_all(&mut state, &mut backend, &[]).await;
    assert!(!state.lines.last().unwrap().text.is_empty());
    backend.shutdown_mcp_async().await;
}
