//! The hub backend against a temporary data folder (no network is used).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use slimllm_core::config::Config;
use slimllm_core::models::{Availability, Entry, Kind};
use slimllm_core::paths::AppPaths;

use super::newly_ready;
use crate::backend::Backend;
use crate::backend::tests::{setup, until};
use crate::hub_state::{HfToken, HubAction, HubReply};
use crate::state::{Action, GuiState, Reply};

/// A backend whose loader points at `dir`, and a hook that counts engine restarts.
async fn hub_setup(dir: &std::path::Path) -> (GuiState, Backend, Arc<AtomicUsize>) {
    let (state, mut backend, _) = setup(None).await;
    let (data, models) = (dir.join("data"), dir.join("models"));
    backend.setup.loader = Some(Arc::new(move || {
        let paths = AppPaths::from_roots(data.clone(), data.clone(), Some(models.clone()));
        Ok((Config::default(), paths))
    }));
    let restarts = Arc::new(AtomicUsize::new(0));
    let counter = restarts.clone();
    backend.models_folder_hook = Some(Arc::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok("done".into())
    }));
    (state, backend, restarts)
}

fn finish(backend: &Backend, result: Result<bool, slimllm_mcp::models_hub::GetError>) {
    backend.tx.send(
        0,
        Reply::Hub(HubReply::DownloadFinished {
            id: "model".into(),
            result,
        }),
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn hub_fetch_lists_models_and_without_a_loader_the_hub_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, _) = hub_setup(dir.path()).await;
    backend.perform(&mut state, Action::Hub(HubAction::Fetch));
    until(&mut state, &mut backend, |s| s.hub.available).await;
    assert!(!state.hub.entries.is_empty());

    backend.setup.loader = None;
    backend.perform(&mut state, Action::Hub(HubAction::Fetch));
    assert!(!state.hub.available);
}

#[tokio::test(flavor = "multi_thread")]
async fn hub_finished_chat_get_refreshes_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, restarts) = hub_setup(dir.path()).await;
    finish(&backend, Ok(true));
    assert!(backend.next(&mut state).await);
    assert!(backend.hub.refresh_pending);

    backend.tick(&mut state, false);
    until(&mut state, &mut backend, |s| !s.model_list.folder_busy).await;
    backend.tick(&mut state, false);
    backend.tick(&mut state, false);
    assert_eq!(restarts.load(Ordering::SeqCst), 1);
    assert!(!backend.hub.refresh_pending);
}

#[tokio::test(flavor = "multi_thread")]
async fn hub_refresh_waits_while_an_answer_streams() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, restarts) = hub_setup(dir.path()).await;
    finish(&backend, Ok(true));
    assert!(backend.next(&mut state).await);

    state.streaming = Some(1);
    assert!(backend.tick(&mut state, false).is_some());
    assert_eq!(restarts.load(Ordering::SeqCst), 0);
    state.streaming = None;
    state.model_list.op_running = true;
    backend.tick(&mut state, false);
    assert_eq!(restarts.load(Ordering::SeqCst), 0);

    state.model_list.op_running = false;
    backend.tick(&mut state, false);
    until(&mut state, &mut backend, |s| !s.model_list.folder_busy).await;
    assert_eq!(restarts.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn hub_get_of_an_unknown_model_fails_without_a_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, restarts) = hub_setup(dir.path()).await;
    backend.perform(&mut state, Action::Hub(HubAction::Get("nothing".into())));
    until(&mut state, &mut backend, |s| s.hub.last_error.is_some()).await;
    until(&mut state, &mut backend, |s| s.hub.available).await;
    backend.tick(&mut state, false);
    assert!(!backend.hub.refresh_pending);
    assert_eq!(restarts.load(Ordering::SeqCst), 0);
    assert_eq!(backend.hub.active.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn hub_cancel_of_a_job_that_does_not_exist_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, _) = hub_setup(dir.path()).await;
    backend.perform(&mut state, Action::Hub(HubAction::Fetch));
    until(&mut state, &mut backend, |s| s.hub.available).await;
    state.hub.downloading.insert("x".into(), (1, 2));
    backend.perform(&mut state, Action::Hub(HubAction::Cancel("x".into())));
    assert!(state.hub.downloading.contains_key("x"));
}

#[tokio::test(flavor = "multi_thread")]
async fn hub_refused_token_is_not_saved() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, _) = hub_setup(dir.path()).await;
    let token = HfToken::new("not a token".into());
    backend.perform(&mut state, Action::Hub(HubAction::HfConnect(token)));
    until(&mut state, &mut backend, |s| s.hub.last_error.is_some()).await;
    assert!(!state.hub.hf.connected);
    assert!(!slimllm_core::hf::path(&dir.path().join("data")).exists());
    assert!(
        !state
            .hub
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("not a token")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn hub_disconnect_forgets_the_saved_token() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, _) = hub_setup(dir.path()).await;
    let data = dir.path().join("data");
    slimllm_core::hf::save(&data, "hf_abcdefgh").unwrap();
    state.hub.hf.connected = true;
    backend.perform(&mut state, Action::Hub(HubAction::HfDisconnect));
    until(&mut state, &mut backend, |s| !s.hub.hf.connected).await;
    assert_eq!(slimllm_core::hf::load(&data), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn backend_refresh_reads_the_models_folder_from_the_loader() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, _) = hub_setup(dir.path()).await;
    let seen = Arc::new(std::sync::Mutex::new(None));
    let record = seen.clone();
    backend.models_folder_hook = Some(Arc::new(move |folder| {
        *record.lock().unwrap() = Some(folder);
        Ok("done".into())
    }));
    backend.models_folder = Some(dir.path().join("old"));
    backend.perform(&mut state, Action::RefreshModels);
    until(&mut state, &mut backend, |s| !s.model_list.folder_busy).await;
    assert_eq!(
        seen.lock().unwrap().clone(),
        Some(dir.path().join("models"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn loading_a_new_local_model_refreshes_the_router_first() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, restarts) = hub_setup(dir.path()).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    backend.router = Arc::new(slimllm_core::engine::RouterClient::new(url, None).unwrap());

    let restarted = Arc::new(tokio::sync::Notify::new());
    let signal = Arc::clone(&restarted);
    let count = Arc::clone(&restarts);
    backend.models_folder_hook = Some(Arc::new(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        signal.notify_one();
        Ok("Model list refreshed.".into())
    }));
    tokio::spawn(async move {
        // The old router's list does not contain the file that appeared on disk.
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0_u8; 1024];
        let count = socket.read(&mut request).await.unwrap();
        assert!(request[..count].starts_with(b"GET /models "));
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"data\":[]}",
            )
            .await
            .unwrap();
        drop(socket);
        restarted.notified().await;
        mock_engine::serve_ready(listener, true).await.unwrap();
    });

    let model = mock_engine::MOCK_MODEL_2_ID;
    state.hub.available = true;
    state.hub.entries = vec![chat(model, Availability::Ready)];
    state.choose_model(model);
    let action = state.request_load().unwrap();
    backend.perform(&mut state, action);
    assert!(state.model_list.folder_busy);
    state.input = "Keep this draft".into();
    assert!(state.submit().is_none());
    assert_eq!(state.input, "Keep this draft");
    until(&mut state, &mut backend, |s| !s.model_list.op_running).await;
    assert_eq!(restarts.load(Ordering::SeqCst), 1);
    assert!(
        state.model_list.op_error.is_none(),
        "{:?}",
        state.model_list.op_error
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_already_listed_by_the_router_loads_without_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut backend, restarts) = hub_setup(dir.path()).await;
    let model = mock_engine::MOCK_MODEL_2_ID;
    state.hub.available = true;
    state.hub.entries = vec![chat(model, Availability::Ready)];
    state.choose_model(model);
    let action = state.request_load().unwrap();
    backend.perform(&mut state, action);
    until(&mut state, &mut backend, |s| !s.model_list.op_running).await;
    assert_eq!(restarts.load(Ordering::SeqCst), 0);
    assert!(state.model_list.op_error.is_none());
}

fn chat(engine_id: &str, availability: Availability) -> Entry {
    Entry {
        id: engine_id.into(),
        kind: Kind::Chat,
        name: engine_id.into(),
        about: String::new(),
        files: Vec::new(),
        licence: String::new(),
        gated: false,
        min_vram_mib: None,
        suggested: false,
        place: None,
        engine_id: Some(engine_id.into()),
        page: None,
        local_bytes: None,
        availability,
    }
}

#[test]
fn hub_rescan_refreshes_only_for_the_chosen_model() {
    let missing = [chat("a", Availability::Download { bytes_left: 5 })];
    let found = [chat("a", Availability::Ready)];
    assert!(newly_ready(&missing, &found, Some("a")));
    assert!(!newly_ready(&missing, &found, Some("b")));
    assert!(!newly_ready(&missing, &found, None));
    assert!(!newly_ready(&found, &found, Some("a")));
}
