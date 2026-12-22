//! The model-list tools through the MCP protocol (task 18.10, Rule 17): each one with a success
//! and a failure. Nothing is downloaded here: the download job is tested in `models_hub`.

use serde_json::json;
use slimllm_core::config::Config;
mod common;
use common::{Setup, call, setup};

fn text(result: &rmcp::model::CallToolResult) -> String {
    format!("{:?} {:?}", result.content, result.structured_content)
}

fn token_file(fixture: &Setup) -> std::path::PathBuf {
    slimllm_core::hf::path(&fixture._tmp.path().join("data"))
}

#[tokio::test]
async fn models_list_shows_the_models_folder_and_the_starters() {
    let fixture = setup(Config::default()).await;
    let result = call(&fixture, "models_list", json!({})).await;
    assert_eq!(result.is_error, Some(false), "{:?}", result.content);
    let response = result.structured_content.unwrap();
    assert!(response["gpu_vram_mib"].is_number() || response["gpu_vram_mib"].is_null());
    let models = response["models"].clone();
    let models = models.as_array().unwrap();
    let tiny = models
        .iter()
        .find(|m| m["kind"] == "chat" && m["availability"] == "ready");
    assert!(tiny.is_some(), "{models:?}");
    assert!(models.iter().any(|m| m["id"] == "small"));
    let small = models.iter().find(|m| m["id"] == "small").unwrap();
    assert_eq!(small["min_vram_mib"], 6000);
    assert!(small["suggested"].is_boolean());
    let chat_only = call(&fixture, "models_list", json!({"kind": "chat"})).await;
    let chat = chat_only.structured_content.unwrap()["models"].clone();
    assert!(chat.as_array().unwrap().iter().all(|m| m["kind"] == "chat"));

    let bad = call(&fixture, "models_list", json!({"kind": "video"})).await;
    assert_eq!(bad.is_error, Some(true));
    assert!(text(&bad).contains("video"));
}

#[tokio::test]
async fn models_scan_counts_and_refuses_a_missing_folder() {
    let fixture = setup(Config::default()).await;
    let ok = call(&fixture, "models_scan", json!({})).await;
    assert_eq!(ok.is_error, Some(false), "{:?}", ok.content);
    assert!(ok.structured_content.unwrap().get("matched").is_some());

    let missing = fixture._tmp.path().join("no-such-folder");
    let bad = call(
        &fixture,
        "models_scan",
        json!({"folder": missing.display().to_string()}),
    )
    .await;
    assert_eq!(bad.is_error, Some(true));
    assert!(text(&bad).contains("not a folder"));
}

#[tokio::test]
async fn models_get_says_a_ready_model_is_here_and_refuses_an_unknown_one() {
    let fixture = setup(Config::default()).await;
    let list = call(&fixture, "models_list", json!({"kind": "chat"})).await;
    let list = list.structured_content.unwrap()["models"].clone();
    let ready = list
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["availability"] == "ready")
        .unwrap()["id"]
        .clone();
    let ok = call(&fixture, "models_get", json!({"id": ready})).await;
    assert_eq!(ok.is_error, Some(false), "{:?}", ok.content);
    let data = ok.structured_content.unwrap();
    assert_eq!(data["ready"], true);
    assert_eq!(data["started"], false);

    let bad = call(&fixture, "models_get", json!({"id": "no-such-model"})).await;
    assert_eq!(bad.is_error, Some(true));
    assert!(text(&bad).contains("no-such-model"));
}

#[tokio::test]
async fn models_get_status_and_cancel_with_nothing_running() {
    let fixture = setup(Config::default()).await;
    let all = call(&fixture, "models_get_status", json!({})).await;
    assert_eq!(all.is_error, Some(false));
    assert_eq!(all.structured_content.unwrap()["downloads"], json!([]));
    let one = call(&fixture, "models_get_status", json!({"id": "small"})).await;
    let data = one.structured_content.unwrap();
    assert!(data["status"].is_null());
    assert!(data["last_result"].is_null());

    let cancel = call(&fixture, "models_cancel", json!({"id": "small"})).await;
    assert_eq!(cancel.is_error, Some(false));
    assert_eq!(
        cancel.structured_content.as_ref().unwrap()["cancelled"],
        false
    );
    assert!(text(&cancel).contains("nothing to stop"));
}

#[tokio::test]
async fn hf_status_connect_and_disconnect() {
    let fixture = setup(Config::default()).await;
    let status = call(&fixture, "hf_status", json!({})).await;
    assert_eq!(status.is_error, Some(false));
    assert_eq!(status.structured_content.unwrap()["connected"], false);

    // Not shaped like a token: refused before anything is sent, and nothing is saved.
    let bad = call(&fixture, "hf_connect", json!({"token": "not a token"})).await;
    assert_eq!(bad.is_error, Some(true));
    assert!(text(&bad).contains("does not look like"));
    assert!(!text(&bad).contains("not a token"));
    assert!(!token_file(&fixture).exists());

    let none = call(&fixture, "hf_disconnect", json!({})).await;
    assert_eq!(none.is_error, Some(false));
    assert_eq!(none.structured_content.unwrap()["deleted"], false);

    std::fs::create_dir_all(token_file(&fixture).parent().unwrap()).unwrap();
    std::fs::write(token_file(&fixture), "hf_abcdefghijkl\n").unwrap();
    let gone = call(&fixture, "hf_disconnect", json!({})).await;
    assert_eq!(gone.structured_content.unwrap()["deleted"], true);
    assert!(!token_file(&fixture).exists());
}
