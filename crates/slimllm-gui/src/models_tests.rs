//! Model picker against the mock router (two models, one loaded, slow switch).

use std::sync::Arc;
use std::time::Duration;

use slimllm_core::chats::Chat;
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::RouterClient;
use tokio::runtime::Handle;

use crate::backend::Backend;
use crate::backend::tests::{ask, memory_store, until};
use crate::state::{Action, GuiState, Role};

async fn setup(load_delay: Duration) -> (GuiState, Backend) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_with(listener, true, load_delay));
    let settings = ClientSettings {
        base_url: url,
        api_key: None,
        model: None,
    };
    let backend = Backend::new(
        Handle::current(),
        &settings,
        Arc::new(|| {}),
        memory_store(),
    )
    .unwrap();
    (GuiState::new(settings), backend)
}

/// 15.4: the quiet poll every few seconds shows no spinner (with the engine off it spun for
/// two seconds of every five, redrawing the idle window at full speed); a fetch the user
/// asked for still shows one, also when it meets a poll that is already running.
#[tokio::test(flavor = "multi_thread")]
async fn the_quiet_poll_shows_no_spinner_but_a_requested_fetch_does() {
    let (mut state, mut backend) = setup(Duration::ZERO).await;
    backend.tick(&mut state, true);
    assert!(state.model_list.fetching, "the poll ran");
    assert!(!state.model_list.fetch_shown(), "the poll is quiet");
    backend.perform(&mut state, Action::FetchModels);
    assert!(
        state.model_list.fetch_shown(),
        "asked for while the poll runs"
    );
    until(&mut state, &mut backend, |s| !s.model_list.fetching).await;
    assert!(!state.model_list.fetch_shown());
    backend.perform(&mut state, Action::FetchModels);
    assert!(state.model_list.fetch_shown(), "asked for");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_fills_and_choosing_sets_the_model() {
    let (mut state, mut backend) = setup(Duration::ZERO).await;
    state.settings.model = Some("mock-model-2".into());
    assert!(backend.tick(&mut state, true).is_some());
    assert!(state.model_list.fetching);
    until(&mut state, &mut backend, |s| !s.model_list.fetching).await;
    let ids: Vec<&str> = state
        .model_list
        .models
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(ids, ["mock-model", "mock-model-2"]);
    assert!(super::label(&state.model_list.models[0]).contains("(loaded)"));
    assert_eq!(state.settings.model.as_deref(), Some("mock-model"));
    assert_eq!(state.model_status.as_deref(), Some("loaded"));
    state.choose_model("mock-model-2");
    assert_eq!(state.settings.model.as_deref(), Some("mock-model-2"));
    assert_eq!(state.model_status.as_deref(), Some("unloaded"));
    let note = &state.lines.last().unwrap().text;
    assert!(note.contains("loads it with the next message"), "{note}");
    backend.perform(&mut state, Action::FetchModels);
    until(&mut state, &mut backend, |s| !s.model_list.fetching).await;
    assert_eq!(state.settings.model.as_deref(), Some("mock-model-2"));
    assert!(super::is_loaded(&state.model_list.models[0]));
    assert!(!super::is_loaded(&state.model_list.models[1]));
    // Choosing the same model again adds nothing.
    let lines = state.lines.len();
    state.choose_model("mock-model-2");
    assert_eq!(state.lines.len(), lines);
    assert!(state.status_text().contains("Model mock-model-2"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picker_follows_a_model_loaded_by_another_client() {
    let (mut state, mut backend) = setup(Duration::ZERO).await;
    backend.perform(&mut state, Action::FetchModels);
    until(&mut state, &mut backend, |s| !s.model_list.fetching).await;
    assert_eq!(state.settings.model.as_deref(), Some("mock-model"));

    let router = RouterClient::new(&state.settings.base_url, None).unwrap();
    router.unload("mock-model").await.unwrap();
    router.load("mock-model-2").await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !router
            .models()
            .await
            .unwrap()
            .iter()
            .any(|m| m.id == "mock-model-2" && super::is_loaded(m))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    backend.perform(&mut state, Action::FetchModels);
    until(&mut state, &mut backend, |s| !s.model_list.fetching).await;
    assert_eq!(state.settings.model.as_deref(), Some("mock-model-2"));
    assert_eq!(state.model_status.as_deref(), Some("loaded"));
    assert!(!super::is_loaded(&state.model_list.models[0]));
    assert!(super::is_loaded(&state.model_list.models[1]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_send_follows_the_router_before_the_picker_refreshes() {
    let (mut state, mut backend) = setup(Duration::ZERO).await;
    let mut chat = Chat::new();
    chat.model = Some("mock-model-2".into());
    state.open_chat(chat);
    assert_eq!(state.settings.model.as_deref(), Some("mock-model-2"));

    ask(&mut state, &mut backend, "hello");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    assert_eq!(state.settings.model.as_deref(), Some("mock-model"));
    let router = RouterClient::new(&state.settings.base_url, None).unwrap();
    let models = router.models().await.unwrap();
    assert!(super::is_loaded(&models[0]));
    assert!(!super::is_loaded(&models[1]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_switch_shows_loading_then_loaded() {
    let (mut state, mut backend) = setup(Duration::from_millis(1500)).await;
    backend.perform(&mut state, Action::FetchModels);
    until(&mut state, &mut backend, |s| !s.model_list.fetching).await;
    state.choose_model("mock-model-2");
    assert!(!state.wants_model_status());
    ask(&mut state, &mut backend, "hello");
    // No text yet, so the window follows the router.
    assert!(state.wants_model_status());
    let mut saw_loading = false;
    let wait = async {
        while state.streaming.is_some() {
            if backend.tick(&mut state, false).is_some() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            backend.poll(&mut state);
            let loading = state.model_status.as_deref() == Some("loading");
            saw_loading |= loading;
            if loading {
                assert!(state.status_text().contains("loading model"));
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap();
    assert!(saw_loading, "the router reported the model loading");
    assert_eq!(state.model_status.as_deref(), Some("loaded"));
    assert_eq!(state.lines.last().unwrap().role, Role::Assistant);
    assert!(!state.wants_model_status());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_fetch_shows_the_error() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let settings = ClientSettings {
        base_url: format!("http://127.0.0.1:{port}"),
        api_key: None,
        model: None,
    };
    let mut backend = Backend::new(
        Handle::current(),
        &settings,
        Arc::new(|| {}),
        memory_store(),
    )
    .unwrap();
    let mut state = GuiState::new(settings);
    backend.perform(&mut state, Action::FetchModels);
    until(&mut state, &mut backend, |s| !s.model_list.fetching).await;
    assert!(state.model_list.error.is_some());
    assert!(state.model_list.models.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn load_then_unload_follow_the_router_and_buttons_follow_the_state() {
    let (mut state, mut backend) = setup(Duration::from_millis(1200)).await;
    backend.perform(&mut state, Action::FetchModels);
    until(&mut state, &mut backend, |s| !s.model_list.fetching).await;
    assert_eq!(state.settings.model.as_deref(), Some("mock-model"));
    assert_eq!(state.load_blocked(), Some("The model is already loaded."));
    assert!(state.request_load().is_none());
    state.choose_model("mock-model-2");
    assert!(state.load_blocked().is_none(), "an unloaded model can load");
    assert_eq!(
        state.unload_target().as_deref(),
        Some("mock-model"),
        "Unload frees the loaded model, not the chosen one"
    );

    let load = state.request_load().expect("load is allowed");
    assert!(matches!(load, Action::LoadModel(ref m) if m == "mock-model-2"));
    assert!(
        state.request_load().is_none(),
        "no second request while busy"
    );
    backend.perform(&mut state, load);
    let mut old_chat = Chat::new();
    old_chat.model = Some("mock-model".into());
    state.open_chat(old_chat.clone());
    assert_eq!(state.settings.model.as_deref(), Some("mock-model-2"));
    until(&mut state, &mut backend, |s| !s.model_list.op_running).await;
    assert_eq!(state.model_status.as_deref(), Some("loading"));
    assert!(state.wants_model_status(), "the window follows the router");
    assert!(state.load_blocked().is_some(), "no Load while loading");
    // Poll like the window does until the router says loaded.
    let wait = async {
        while state.model_status.as_deref() != Some("loaded") {
            backend.tick(&mut state, false);
            tokio::time::sleep(Duration::from_millis(50)).await;
            backend.poll(&mut state);
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap();
    assert_eq!(state.load_blocked(), Some("The model is already loaded."));
    state.open_chat(old_chat);
    assert_eq!(state.settings.model.as_deref(), Some("mock-model-2"));
    ask(&mut state, &mut backend, "hello");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    let router = RouterClient::new(&state.settings.base_url, None).unwrap();
    let models = router.models().await.unwrap();
    assert!(super::is_loaded(&models[1]));

    // Unload is off while an answer streams, on otherwise.
    state.streaming = Some(99);
    assert!(state.unload_blocked().unwrap().contains("Stop"));
    state.streaming = None;
    let unload = state.request_unload().expect("unload is allowed");
    backend.perform(&mut state, unload);
    until(&mut state, &mut backend, |s| {
        !s.model_list.op_running && s.model_status.as_deref() == Some("unloaded")
    })
    .await;
    assert!(state.model_list.op_error.is_none());
    assert_eq!(state.unload_blocked(), Some("The model is not loaded."));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_load_that_cannot_reach_the_engine_says_so() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let settings = ClientSettings {
        base_url: format!("http://127.0.0.1:{port}"),
        api_key: None,
        model: Some("m".into()),
    };
    let mut backend = Backend::new(
        Handle::current(),
        &settings,
        Arc::new(|| {}),
        memory_store(),
    )
    .unwrap();
    let mut state = GuiState::new(settings);
    state.model_status = Some("unloaded".into());
    let load = state.request_load().unwrap();
    backend.perform(&mut state, load);
    until(&mut state, &mut backend, |s| !s.model_list.op_running).await;
    let error = state.model_list.op_error.clone().unwrap();
    assert!(error.starts_with("Could not load the model"), "{error}");
    assert!(state.status_text().contains("Could not load the model"));
    // A new attempt clears the old error.
    assert!(state.request_load().is_some());
    assert!(state.model_list.op_error.is_none());
}

#[test]
fn the_bar_shows_a_personality_preview() {
    let mut state = GuiState::new(ClientSettings {
        base_url: "http://x".into(),
        api_key: None,
        model: None,
    });
    assert_eq!(state.prompt_preview(), "No personality");
    state.use_prompt(Some(0));
    assert!(!state.prompt_preview().is_empty() && state.prompt_preview() != "No personality");
}

fn picked(chosen: &str, models: &[(&str, &str)]) -> GuiState {
    let mut state = GuiState::new(ClientSettings {
        base_url: "http://127.0.0.1:1".into(),
        api_key: None,
        model: None,
    });
    state.model_list.models = models
        .iter()
        .map(|(id, status)| slimllm_core::engine::ModelEntry {
            id: (*id).into(),
            status: Some((*status).into()),
            size_bytes: None,
        })
        .collect();
    state.choose_model(chosen);
    state
}

#[test]
fn a_newly_loaded_model_clears_an_old_load_error() {
    let mut state = picked("b", &[("b", "unloaded")]);
    state.on_model_op(true, "b", Err("old router did not list the model".into()));
    let mut models = state.model_list.models.clone();
    models[0].status = Some("loaded".into());
    state.on_models(Ok(models));
    assert_eq!(state.model_status.as_deref(), Some("loaded"));
    assert!(state.model_list.op_error.is_none());

    state.on_model_op(false, "b", Err("cannot unload".into()));
    state.on_models(Ok(state.model_list.models.clone()));
    assert!(state.model_list.op_error.is_some());
}

/// The accent outline marks the next step: Load for a chosen model that is not in memory,
/// Unload while any model is, nothing while the chosen one loads.
#[test]
fn the_next_step_is_outlined_load_or_unload() {
    use super::NextStep;
    let state = picked("b", &[("a", "unloaded"), ("b", "unloaded")]);
    assert_eq!(state.next_step(), Some(NextStep::Load));
    let state = picked("a", &[("a", "loaded"), ("b", "unloaded")]);
    assert_eq!(
        state.next_step(),
        Some(NextStep::Unload),
        "the chosen model is in memory"
    );
    let state = picked("a", &[("a", "loading"), ("b", "unloaded")]);
    assert_eq!(state.next_step(), None, "nothing while it loads");

    // Another model holds the memory: Unload is next, and it frees that model, not the
    // chosen one.
    let mut state = picked("b", &[("a", "loaded"), ("b", "unloaded")]);
    assert_eq!(state.next_step(), Some(NextStep::Unload));
    assert_eq!(state.unload_target().as_deref(), Some("a"));
    let unload = state
        .request_unload()
        .expect("Unload frees the loaded model");
    assert!(matches!(unload, Action::UnloadModel(ref m) if m == "a"));
    assert_eq!(state.next_step(), None, "nothing while the engine works");
    state.on_model_op(false, "a", Ok(()));
    assert_eq!(
        state.settings.model.as_deref(),
        Some("b"),
        "the choice stays"
    );
    assert_eq!(state.next_step(), Some(NextStep::Load), "then Load is next");
    assert_eq!(state.unload_blocked(), Some("The model is not loaded."));

    // Load it: nothing is outlined while it loads, then Unload is.
    let load = state.request_load().expect("Load is allowed");
    assert!(matches!(load, Action::LoadModel(ref m) if m == "b"));
    state.on_model_op(true, "b", Ok(()));
    assert_eq!(state.next_step(), None);
    state.model_list.models[1].status = Some("loaded".into());
    state.model_status = Some("loaded".into());
    assert_eq!(state.next_step(), Some(NextStep::Unload));
}

/// Unloading the chosen model itself leaves both buttons plain until a model is chosen.
#[test]
fn unloading_the_chosen_model_outlines_nothing_until_a_model_is_chosen() {
    use super::NextStep;
    let mut state = picked("a", &[("a", "loaded"), ("b", "unloaded")]);
    let unload = state.request_unload().unwrap();
    assert!(matches!(unload, Action::UnloadModel(ref m) if m == "a"));
    state.on_model_op(false, "a", Ok(()));
    assert_eq!(state.next_step(), None);
    state.choose_model("a");
    assert_eq!(state.next_step(), Some(NextStep::Load), "chosen again");
}

/// Choosing another model only changes the choice: the loaded model stays in memory until
/// Unload is pressed (the router would swap models on any request naming the new one).
#[tokio::test(flavor = "multi_thread")]
async fn choosing_another_model_never_unloads_the_loaded_one() {
    let (mut state, mut backend) = setup(Duration::ZERO).await;
    backend.perform(&mut state, Action::FetchModels);
    until(&mut state, &mut backend, |s| !s.model_list.fetching).await;
    assert_eq!(state.settings.model.as_deref(), Some("mock-model"));
    state.choose_model("mock-model-2");
    // Run the window's background work (polls, token count) for a while.
    for _ in 0..20 {
        backend.tick(&mut state, false);
        backend.measure_context(&mut state);
        tokio::time::sleep(Duration::from_millis(50)).await;
        backend.poll(&mut state);
    }
    let router = RouterClient::new(&state.settings.base_url, None).unwrap();
    let models = router.models().await.unwrap();
    assert!(super::is_loaded(&models[0]), "still loaded: {models:?}");
    assert!(!super::is_loaded(&models[1]));
    assert_eq!(state.settings.model.as_deref(), Some("mock-model-2"));
    assert_eq!(state.next_step(), Some(super::NextStep::Unload));
}
