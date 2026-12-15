//! Phase 10.2: every new Chat, engine, key, diagnostics, Internet and configured-MCP tool
//! is called through the MCP protocol with local mock services.

use axum::Router;
use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use axum::routing::get;
use serde_json::{Value, json};
use slimllm_core::config::Config;
mod common;
use common::{call, mock_entry, setup};

/// A list result as a legacy peer gets it: `structuredContent` must be an object there, so a
/// list is carried only by the first text block.
fn list_of(result: rmcp::model::CallToolResult) -> Value {
    assert_eq!(result.structured_content, None);
    serde_json::from_str(&result.content[0].as_text().unwrap().text).unwrap()
}

#[tokio::test]
async fn saved_chat_tools_create_read_save_rename_and_delete() {
    let setup = setup(Config::default()).await;
    assert_eq!(
        list_of(call(&setup, "list_saved_chats", json!({})).await),
        json!([])
    );

    let created = call(&setup, "create_saved_chat", json!({"title": "First"})).await;
    assert_eq!(created.is_error, Some(false));
    let id = created.structured_content.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let read = call(&setup, "get_saved_chat", json!({"id": id})).await;
    let mut chat = read.structured_content.unwrap();
    assert_eq!(chat["title"], "First");
    chat["messages"] = json!([{"role":"user","content":"hello","time":"2026-11-18T00:00:00Z"}]);
    assert_eq!(
        call(&setup, "save_saved_chat", json!({"chat": chat}))
            .await
            .is_error,
        Some(false)
    );
    assert_eq!(
        call(
            &setup,
            "rename_saved_chat",
            json!({"id": id, "title": "Renamed"})
        )
        .await
        .is_error,
        Some(false)
    );
    assert_eq!(
        call(&setup, "get_saved_chat", json!({"id": id}))
            .await
            .structured_content
            .unwrap()["title"],
        "Renamed"
    );
    assert_eq!(
        call(&setup, "delete_saved_chat", json!({"id": id}))
            .await
            .is_error,
        Some(false)
    );
    assert_eq!(
        list_of(call(&setup, "list_saved_chats", json!({})).await),
        json!([])
    );
}

#[tokio::test]
async fn preset_prompt_profile_and_model_folder_tools_are_called() {
    let mut config = Config::default();
    config.mcp_server.allow_engine_control = true;
    let setup = setup(config).await;
    let initial = call(&setup, "list_chat_presets", json!({}))
        .await
        .structured_content
        .unwrap();
    assert!(
        initial["presets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "precise")
    );
    assert_eq!(
        call(
            &setup,
            "save_sampler_preset",
            json!({"preset":{"name":"test","temperature":0.4}})
        )
        .await
        .is_error,
        Some(false)
    );
    assert_eq!(
        call(&setup, "delete_sampler_preset", json!({"name":"test"}))
            .await
            .is_error,
        Some(false)
    );
    assert_eq!(
        call(
            &setup,
            "save_system_prompt",
            json!({"name":"test","prompt":"Be brief."})
        )
        .await
        .is_error,
        Some(false)
    );
    assert_eq!(
        call(&setup, "delete_system_prompt", json!({"name":"test"}))
            .await
            .is_error,
        Some(false)
    );
    let profiles = list_of(call(&setup, "list_profiles", json!({})).await);
    assert!(
        profiles
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "default")
    );

    // Both configuration-changing engine operations reach the restart path. The test
    // executable is intentionally absent, so the result is a plain process-start error.
    let mode = call(&setup, "set_load_mode", json!({"mode":"smart"})).await;
    assert_eq!(mode.is_error, Some(true));
    assert!(
        mode.content[0]
            .as_text()
            .unwrap()
            .text
            .contains("cannot start")
    );
    let profiles = list_of(call(&setup, "list_profiles", json!({})).await);
    assert_eq!(profiles[0]["ctx_size"], 8192);
    assert_eq!(profiles[0]["cache_type"], "f16");
    let folder = setup._tmp.path().join("models");
    let changed = call(&setup, "set_models_folder", json!({"folder":folder})).await;
    assert_eq!(changed.is_error, Some(true));
    assert!(
        changed.content[0]
            .as_text()
            .unwrap()
            .text
            .contains("cannot start")
    );
    assert_eq!(
        std::fs::read_to_string(setup._tmp.path().join("data/models_folder.txt")).unwrap(),
        folder.display().to_string()
    );
    let refresh = call(&setup, "refresh_models", json!({})).await;
    assert_eq!(refresh.is_error, Some(true));
    assert!(
        refresh.content[0]
            .as_text()
            .unwrap()
            .text
            .contains("cannot start")
    );
}

#[tokio::test]
async fn key_doctor_and_benchmark_tools_are_called_without_exposing_existing_keys() {
    let setup = setup(Config::default()).await;
    let listing = call(&setup, "list_api_keys", json!({})).await;
    assert_eq!(listing.structured_content.unwrap()["unnamed_count"], 0);
    let created = call(&setup, "create_api_key", json!({"name":"test-key"})).await;
    let secret = created.content[0].as_text().unwrap().text.clone();
    assert!(secret.contains("sl-"));
    let listed = call(&setup, "list_api_keys", json!({})).await;
    let listing = listed.structured_content.unwrap();
    assert_eq!(listing["named"][0]["name"], "test-key");
    assert!(!serde_json::to_string(&listing).unwrap().contains("sl-"));
    assert_eq!(
        call(&setup, "revoke_api_key", json!({"name":"test-key"}))
            .await
            .is_error,
        Some(false)
    );

    let doctor = call(&setup, "doctor", json!({})).await;
    assert_eq!(doctor.is_error, Some(true));
    assert!(
        doctor.content[0]
            .as_text()
            .unwrap()
            .text
            .contains("cannot run slimllm doctor")
    );
    let bench = call(
        &setup,
        "benchmark",
        json!({"prompt":"hello","count":1,"max_tokens":8}),
    )
    .await;
    assert_eq!(bench.is_error, Some(false), "{:?}", bench.content);
    assert_eq!(
        bench.structured_content.unwrap()["requests"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

async fn search_endpoint() -> axum::Json<Value> {
    axum::Json(
        json!({"results":[{"title":"local result","url":"https://example.invalid/","content":"local snippet"}]}),
    )
}

async fn page_endpoint() -> impl IntoResponse {
    ([(CONTENT_TYPE, "text/plain")], "mock page content")
}

#[tokio::test]
async fn internet_tools_use_the_local_search_and_fetch_fixture() {
    let app = Router::new()
        .route("/search", get(search_endpoint))
        .route("/page", get(page_endpoint));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut config = Config::default();
    config.client.searxng_url = Some(base.clone());
    config.client.free_search = Some(false);
    let setup = setup(config).await;
    let search = call(&setup, "internet_search", json!({"query":"local test"})).await;
    assert_eq!(search.is_error, Some(false));
    assert!(
        search.content[0]
            .as_text()
            .unwrap()
            .text
            .contains("local result")
    );
    let fetch = call(
        &setup,
        "internet_fetch",
        json!({"url":format!("{base}/page")}),
    )
    .await;
    assert_eq!(fetch.is_error, Some(false));
    assert!(
        fetch.content[0]
            .as_text()
            .unwrap()
            .text
            .contains("mock page content")
    );
}

#[tokio::test]
async fn configured_mcp_tools_resources_and_prompts_keep_approval_rules() {
    let mut config = Config::default();
    config.mcp.push(mock_entry());
    let setup = setup(config).await;
    let listed = call(&setup, "list_configured_mcp", json!({})).await;
    assert_eq!(listed.is_error, Some(false));
    let servers = list_of(listed);
    assert_eq!(servers[0]["name"], "mock");
    assert!(
        servers[0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "echo")
    );

    let echo = call(
        &setup,
        "call_configured_mcp_tool",
        json!({"server":"mock","tool":"echo","arguments":{"text":"approved"}}),
    )
    .await;
    assert_eq!(echo.is_error, Some(false), "{:?}", echo.content);
    let blocked = call(
        &setup,
        "call_configured_mcp_tool",
        json!({"server":"mock","tool":"add","arguments":{"a":1,"b":2}}),
    )
    .await;
    assert_eq!(blocked.is_error, Some(true));
    assert!(
        blocked.content[0]
            .as_text()
            .unwrap()
            .text
            .contains("auto_approve")
    );

    let resource = call(
        &setup,
        "read_configured_resource",
        json!({"server":"mock","uri":"mock://hello"}),
    )
    .await;
    assert_eq!(resource.is_error, Some(false));
    assert!(
        resource.content[0]
            .as_text()
            .unwrap()
            .text
            .contains("Hello, world")
    );
    let prompt = call(
        &setup,
        "get_configured_prompt",
        json!({"server":"mock","name":"greet","arguments":{"name":"Ari"}}),
    )
    .await;
    assert_eq!(prompt.is_error, Some(false));
    assert!(
        serde_json::to_string(&prompt.structured_content.unwrap())
            .unwrap()
            .contains("Ari")
    );
}
