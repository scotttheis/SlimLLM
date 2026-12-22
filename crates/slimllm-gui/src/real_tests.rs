//! 8.17 redesign acceptance against a REAL llama-server (ignored; run by hand):
//!
//! ```text
//! SLIMLLM_ACCEPT_URL=http://127.0.0.1:9393 SLIMLLM_ACCEPT_MODEL=<small model id> \
//! SLIMLLM_ACCEPT_DIR=<chats folder> [SLIMLLM_ACCEPT_TOOL_MODEL=<3/3-tools model id> \
//! SLIMLLM_ACCEPT_MCP="<slimllm.exe>|--config|<file>|mcp"] \
//!   cargo test -p slimllm-gui --lib real_ -- --ignored --nocapture
//! ```
//!
//! It drives the same `GuiState` + `Backend` the window uses (buttons are thin views over
//! these calls, checked headless in view_*_tests). Each step prints a wall-clock time so
//! VRAM samples taken alongside can be matched to Load and Unload.

use std::sync::Arc;
use std::time::{Duration, Instant};

use slimllm_core::chats::{ChatStore, JsonChatStore};
use slimllm_core::client::ClientSettings;
use slimllm_mcp::toolloop::Approval;
use tokio::runtime::Handle;

use crate::backend::Backend;
use crate::backend_mcp::McpSetup;
use crate::state::{Action, GuiState, Role};

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn step(what: &str) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    eprintln!("STEP {:.1} {what}", now.as_secs_f64());
}

fn window(url: &str, model: &str, dir: &str) -> (GuiState, Backend) {
    let settings = ClientSettings {
        base_url: url.into(),
        api_key: None,
        model: Some(model.into()),
    };
    let store: Box<dyn ChatStore> = Box::new(JsonChatStore::new(dir));
    let backend = Backend::new(Handle::current(), &settings, Arc::new(|| {}), store).unwrap();
    (GuiState::new(settings), backend)
}

/// Runs the backend (replies and the once-a-second status poll) until `done`, answering
/// approvals from `answers` (then Deny). Returns how many approvals were asked.
async fn run_until(
    state: &mut GuiState,
    backend: &mut Backend,
    limit: Duration,
    answers: &[Approval],
    done: impl Fn(&GuiState) -> bool,
) -> usize {
    let start = Instant::now();
    let mut asked = 0;
    while !done(state) {
        assert!(start.elapsed() < limit, "timed out after {limit:?}");
        if state.tools.approval.is_some() {
            let answer = answers.get(asked).copied().unwrap_or(Approval::Deny);
            asked += 1;
            state.answer_approval(answer);
            continue;
        }
        backend.poll(state);
        backend.tick(state, false);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    asked
}

async fn answer(state: &mut GuiState, backend: &mut Backend, text: &str) -> String {
    state.input = text.into();
    let send = state.submit().expect("submit sends");
    backend.perform(state, send);
    run_until(state, backend, Duration::from_secs(300), &[], |s| {
        s.streaming.is_none()
    })
    .await;
    let last = state.lines.last().unwrap();
    assert_eq!(last.role, Role::Assistant);
    last.text.clone()
}

/// Re-reads the router's list once a second until the chosen model shows `want`.
async fn status(state: &mut GuiState, backend: &mut Backend, want: &str, secs: u64) {
    let start = Instant::now();
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(secs),
            "model never became {want}: {:?}",
            state.model_status
        );
        backend.perform(state, Action::FetchModels);
        run_until(state, backend, Duration::from_secs(10), &[], |s| {
            !s.model_list.fetching
        })
        .await;
        if state.model_status.as_deref() == Some(want) {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a real llama-server: see the module comment"]
async fn real_redesign_acceptance() {
    let (Some(url), Some(model), Some(dir)) = (
        var("SLIMLLM_ACCEPT_URL"),
        var("SLIMLLM_ACCEPT_MODEL"),
        var("SLIMLLM_ACCEPT_DIR"),
    ) else {
        panic!("set SLIMLLM_ACCEPT_URL, SLIMLLM_ACCEPT_MODEL and SLIMLLM_ACCEPT_DIR");
    };
    let (mut state, mut backend) = window(&url, &model, &dir);
    backend.perform(&mut state, Action::FetchModels);
    run_until(
        &mut state,
        &mut backend,
        Duration::from_secs(10),
        &[],
        |s| !s.model_list.fetching,
    )
    .await;
    step(&format!("start: {model} is {:?}", state.model_status));
    if state.model_status.as_deref() == Some("loaded") {
        let unload = state.request_unload().unwrap();
        backend.perform(&mut state, unload);
        status(&mut state, &mut backend, "unloaded", 60).await;
        tokio::time::sleep(Duration::from_secs(4)).await;
        step("unloaded a leftover load first");
    }
    assert_eq!(state.model_status.as_deref(), Some("unloaded"));

    // Right bar: Load, then Unload is the only enabled button.
    let load = state.request_load().expect("Load enabled while unloaded");
    step("Load pressed");
    backend.perform(&mut state, load);
    status(&mut state, &mut backend, "loaded", 180).await;
    step("loaded");
    assert!(state.load_blocked().is_some() && state.unload_blocked().is_none());
    tokio::time::sleep(Duration::from_secs(6)).await;

    // A streamed conversation, then one cancelled answer (partial text kept).
    let first = answer(
        &mut state,
        &mut backend,
        "Name three colors, one word each.",
    )
    .await;
    step(&format!("answer 1: {first:?}"));
    assert!(!first.trim().is_empty());
    state.input = "Count from 1 to 300, one number per line.".into();
    let send = state.submit().unwrap();
    backend.perform(&mut state, send);
    run_until(
        &mut state,
        &mut backend,
        Duration::from_secs(120),
        &[],
        |s| s.lines.last().is_some_and(|l| l.text.len() > 40),
    )
    .await;
    let stop = state.stop().expect("Stop while streaming");
    backend.perform(&mut state, stop);
    run_until(
        &mut state,
        &mut backend,
        Duration::from_secs(20),
        &[],
        |s| s.streaming.is_none(),
    )
    .await;
    // Stop keeps the partial answer and adds a "Cancelled." note after it.
    assert_eq!(state.lines.last().unwrap().text, "Cancelled.");
    let last = state
        .lines
        .iter()
        .rposition(|l| l.role == Role::Assistant)
        .unwrap();
    let partial = state.lines[last].text.clone();
    step(&format!("cancelled with {} chars kept", partial.len()));
    assert!(partial.len() > 40 && !partial.contains("300"));

    // Chat edits: Redo the last answer, Edit an answer in place, Remove the last question.
    let redo = state.redo_line(last).expect("Redo enabled");
    backend.perform(&mut state, redo);
    run_until(
        &mut state,
        &mut backend,
        Duration::from_secs(300),
        &[],
        |s| s.lines.last().is_some_and(|l| l.text.len() > 40),
    )
    .await;
    let stop = state.stop().unwrap();
    backend.perform(&mut state, stop);
    run_until(
        &mut state,
        &mut backend,
        Duration::from_secs(20),
        &[],
        |s| s.streaming.is_none(),
    )
    .await;
    step("redo answered (stopped early)");
    let answer_line = state
        .lines
        .iter()
        .position(|l| l.role == Role::Assistant)
        .unwrap();
    state.begin_edit_line(answer_line);
    state.editing.as_mut().unwrap().1 = "Red, green and violet.".into();
    state.finish_edit_answer(true);
    let reply = answer(
        &mut state,
        &mut backend,
        "Repeat the third color from your first answer, one word only.",
    )
    .await;
    step(&format!("after edit: {reply:?}"));
    assert!(reply.to_lowercase().contains("violet"), "{reply}");
    let question = state
        .lines
        .iter()
        .rposition(|l| l.role == Role::User)
        .unwrap();
    state.remove_line(question);
    assert!(state.input.starts_with("Repeat the third color"));
    state.input.clear();
    backend.save(&mut state);
    let id = state.chat.id.clone();
    let kept: Vec<String> = state
        .lines
        .iter()
        .filter(|l| matches!(l.role, Role::User | Role::Assistant))
        .map(|l| l.text.clone())
        .collect();
    step(&format!("saved chat {id} with {} messages", kept.len()));

    // "Restart": a new state and backend over the same folder resume the edited chat.
    let (mut again, mut backend2) = window(&url, &model, &dir);
    let open = again.open(&id).expect("open");
    backend2.perform(&mut again, open);
    run_until(
        &mut again,
        &mut backend2,
        Duration::from_secs(10),
        &[],
        |s| s.chat.id == id,
    )
    .await;
    let resumed: Vec<String> = again
        .lines
        .iter()
        .filter(|l| matches!(l.role, Role::User | Role::Assistant))
        .map(|l| l.text.clone())
        .collect();
    assert_eq!(resumed, kept);
    assert!(resumed.iter().any(|t| t == "Red, green and violet."));
    let reply = answer(&mut again, &mut backend2, "Which color did you name last?").await;
    step(&format!("resumed chat answers: {reply:?}"));

    // Unload frees the model.
    status(&mut again, &mut backend2, "loaded", 10).await;
    let unload = again.request_unload().expect("Unload enabled while loaded");
    step("Unload pressed");
    backend2.perform(&mut again, unload);
    status(&mut again, &mut backend2, "unloaded", 60).await;
    step("unloaded");
    assert!(again.unload_blocked().is_some() && again.load_blocked().is_none());
    tokio::time::sleep(Duration::from_secs(6)).await;
    step("done");
}

/// The 8.10 MCP check with `slimllm mcp` as a stdio server and a "3/3 tools" model.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a real llama-server: see the module comment"]
async fn real_mcp_approve_and_deny() {
    let (Some(url), Some(model), Some(dir), Some(mcp)) = (
        var("SLIMLLM_ACCEPT_URL"),
        var("SLIMLLM_ACCEPT_TOOL_MODEL"),
        var("SLIMLLM_ACCEPT_DIR"),
        var("SLIMLLM_ACCEPT_MCP"),
    ) else {
        panic!("set SLIMLLM_ACCEPT_URL, _TOOL_MODEL, _DIR and _MCP");
    };
    let mut parts = mcp.split('|').map(str::to_owned);
    let mut entry = crate::tools::tests::entry("slimllm", &[]);
    entry.command = parts.next();
    entry.args = parts.collect();
    entry.timeout_secs = 60;
    let (mut state, mut backend) = window(&url, &model, &dir);
    let logs = tempfile::tempdir().unwrap();
    let setup = McpSetup {
        entries: vec![entry],
        logs_dir: logs.path().to_path_buf(),
        max_tool_rounds: 4,
    };
    backend.start_mcp(&mut state, &setup);
    backend.wait_mcp().await;
    run_until(
        &mut state,
        &mut backend,
        Duration::from_secs(30),
        &[],
        |s| s.tools.started,
    )
    .await;
    step(&format!("MCP: {}", state.status_text()));

    let ask = "Use the slimllm__list_models tool, then tell me how many models it lists.";
    state.input = ask.into();
    let send = state.submit().unwrap();
    backend.perform(&mut state, send);
    let asked = run_until(
        &mut state,
        &mut backend,
        Duration::from_secs(400),
        &[Approval::Once],
        |s| s.streaming.is_none(),
    )
    .await;
    let tool = state.lines.iter().find_map(|l| l.tool.as_ref());
    step(&format!(
        "approved: asked {asked}, tool {:?}, answer {:?}",
        tool.map(|t| (&t.name, t.is_error, &t.result)),
        state.lines.last().map(|l| &l.text)
    ));
    assert!(asked >= 1 && tool.is_some());

    state.input = "Call slimllm__list_models once more.".into();
    let send = state.submit().unwrap();
    backend.perform(&mut state, send);
    let asked = run_until(
        &mut state,
        &mut backend,
        Duration::from_secs(400),
        &[Approval::Deny],
        |s| s.streaming.is_none(),
    )
    .await;
    step(&format!(
        "denied: asked {asked}, answer {:?}",
        state.lines.last().map(|l| &l.text)
    ));
    assert!(asked >= 1);
    let after = answer(&mut state, &mut backend, "Say OK.").await;
    step(&format!("chat still usable: {after:?}"));
    assert!(!after.trim().is_empty());
    backend.shutdown_mcp_async().await;
}
