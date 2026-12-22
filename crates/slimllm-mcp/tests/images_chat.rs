//! Chat takes the graphics card back from this server's own Images.

use std::time::Duration;

use serde_json::json;
use slimllm_core::engine::lease;
use slimllm_image::fakes::FakeEngine;

mod images_support;
use images_support::{call, error_text, finish, ok, setup_at};

const REFUSAL: &str = "A picture is being made. Wait for it, or press Stop in Images.";

async fn engine() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    url
}

#[tokio::test]
async fn chat_gives_an_idle_picture_model_back_first() {
    let url = engine().await;
    let s = setup_at(FakeEngine::new(), &url).await;
    ok(call(&s, "image_load", json!({})).await);
    assert!(lease::lease_file(&s.paths).exists());
    ok(call(&s, "chat", json!({"prompt": "hi", "model": "m"})).await);
    assert!(!lease::lease_file(&s.paths).exists());
    let status = ok(call(&s, "image_status", json!({})).await);
    assert_eq!(status["holds_gpu"], false);
    assert_eq!(status["loaded"], false);
}

#[tokio::test]
async fn chat_is_refused_while_a_picture_is_being_made() {
    let url = engine().await;
    let engine = FakeEngine::new()
        .steps(50)
        .step_delay(Duration::from_millis(100));
    let s = setup_at(engine, &url).await;
    ok(call(&s, "image_create", json!({"prompt": "a fox"})).await);
    for name in ["chat", "benchmark"] {
        let refused = error_text(call(&s, name, json!({"prompt": "hi", "model": "m"})).await);
        assert_eq!(refused, REFUSAL, "{name}");
    }
    // The picture was not cancelled.
    let status = ok(call(&s, "image_status", json!({})).await);
    assert_eq!(status["state"], "working");
    ok(call(&s, "image_stop", json!({})).await);
}

#[tokio::test]
async fn a_finished_picture_does_not_hold_up_the_next_chat() {
    let url = engine().await;
    let s = setup_at(FakeEngine::new(), &url).await;
    ok(call(&s, "image_create", json!({"prompt": "a fox"})).await);
    finish(&s).await;
    ok(call(&s, "chat", json!({"prompt": "hi", "model": "m"})).await);
    assert!(!lease::lease_file(&s.paths).exists());
}
