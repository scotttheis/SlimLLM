//! Sampling and elicitation with `mock-mcp --ask-client`: the model calls the server's
//! `ask_sampling` / `ask_elicit` tool, the server asks the window, and the tool result shows
//! what the window answered.

use std::time::Duration;

use slimllm_mcp::client::ServerRequest;
use slimllm_mcp::toolloop::Approval;

use crate::backend::Backend;
use crate::backend::tests::{ask, memory_store, until};
use crate::state::GuiState;
use crate::tools::tests::{entry, setup};

async fn asking_setup() -> (GuiState, Backend, tempfile::TempDir) {
    let mut ask_entry = entry("ask", &["--ask-client"]);
    ask_entry.sampling = true;
    setup(vec![ask_entry], memory_store()).await
}

/// Asks the model to call `tool`, approves the call and waits for the server's request.
async fn call_until_request(state: &mut GuiState, backend: &mut Backend, tool: &str) {
    ask(state, backend, &format!("CALL ask__{tool} {{}}"));
    until(state, backend, |s| s.tools.approval.is_some()).await;
    state.answer_approval(Approval::Once);
    until(state, backend, |s| s.server_requests.active.is_some()).await;
}

/// The tool result the model got (the server returns what the window answered).
async fn tool_result(state: &mut GuiState, backend: &mut Backend) -> String {
    let wait = until(state, backend, |s| s.streaming.is_none());
    tokio::time::timeout(Duration::from_secs(20), wait)
        .await
        .unwrap();
    let block = state
        .lines
        .iter()
        .rev()
        .find_map(|l| l.tool.clone())
        .unwrap();
    block.result.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn sampling_is_shown_and_answered_or_refused() {
    let (mut state, mut backend, _tmp) = asking_setup().await;
    call_until_request(&mut state, &mut backend, "ask_sampling").await;
    let active = state.server_requests.active.as_ref().unwrap();
    let ServerRequest::Sampling {
        server, request, ..
    } = &active.request
    else {
        panic!("expected sampling");
    };
    assert_eq!(server, "ask");
    assert!(request.messages.iter().any(|(_, text)| text == "Say hi"));
    state.answer_sampling(true);
    let result = tool_result(&mut state, &mut backend).await;
    // The server's hint "model-2" named a local model.
    assert!(result.contains("mock-model-2"), "{result}");
    assert!(result.contains("Hello from mock engine."), "{result}");

    call_until_request(&mut state, &mut backend, "ask_sampling").await;
    state.answer_sampling(false);
    let result = tool_result(&mut state, &mut backend).await;
    assert!(result.contains("code"), "refused: {result}");
    backend.shutdown_mcp_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn elicitation_forms_are_checked_sent_declined_and_cancelled() {
    let (mut state, mut backend, _tmp) = asking_setup().await;
    call_until_request(&mut state, &mut backend, "ask_elicit").await;
    let active = state.server_requests.active.as_mut().unwrap();
    let ServerRequest::Elicitation { form, .. } = &active.request else {
        panic!("expected elicitation");
    };
    assert_eq!(form.message, "Who are you?");
    let age = form.fields.iter().position(|f| f.name == "age").unwrap();
    let name = form.fields.iter().position(|f| f.name == "name").unwrap();
    active.values[age] = "old".into();
    state.send_elicitation();
    let active = state.server_requests.active.as_mut().expect("still open");
    assert!(active.error.as_deref().unwrap().contains("whole number"));
    active.values[age] = String::new();
    active.values[name] = "Ada".into();
    state.send_elicitation();
    assert!(state.server_requests.active.is_none());
    let result = tool_result(&mut state, &mut backend).await;
    assert!(
        result.contains(r#""action":"accept""#) && result.contains("Ada"),
        "{result}"
    );

    call_until_request(&mut state, &mut backend, "ask_elicit").await;
    state.reject_elicitation(true);
    let result = tool_result(&mut state, &mut backend).await;
    assert!(result.contains("decline"), "{result}");

    call_until_request(&mut state, &mut backend, "ask_elicit").await;
    state.reject_elicitation(false);
    let result = tool_result(&mut state, &mut backend).await;
    assert!(result.contains("cancel"), "{result}");
    backend.shutdown_mcp_async().await;
}
