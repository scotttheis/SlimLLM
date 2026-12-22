//! `image_improve` through MCP, with the fake picture engine.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde_json::json;
use slimllm_image::fakes::FakeEngine;
use slimllm_image::store::Store;
use slimllm_image::store_types::TurnKind;

mod images_support;
use images_support::{call, error_text, finish, made, ok, setup, setup_with};

#[tokio::test]
async fn improving_a_finished_picture_adds_an_improve_turn() {
    let s = setup(FakeEngine::new()).await;
    let first = made(&s, "a fox").await;
    let conversation = &first["conversation"];
    let args = json!({"conversation": conversation});
    let started = ok(call(&s, "image_improve", args.clone()).await);
    assert_eq!(&started["conversation"], conversation);
    assert_ne!(started["turn"], first["turn"]);
    finish(&s).await;
    let store = Store::new(s.paths.data_dir().join("images"));
    let id = conversation.as_str().unwrap();
    let turns = store.open(id, &|_| false, false).unwrap().turns;
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1].kind, TurnKind::Improve);
}

#[tokio::test]
async fn improving_an_unknown_conversation_fails() {
    let s = setup(FakeEngine::new()).await;
    let args = json!({"conversation": "nope"});
    let why = error_text(call(&s, "image_improve", args).await);
    assert!(!why.is_empty());
}

#[tokio::test]
async fn a_missing_model_names_how_to_get_it() {
    let there = Arc::new(AtomicBool::new(false));
    let s = setup_with(FakeEngine::new(), "http://127.0.0.1:1", there).await;
    let first = made(&s, "a fox").await;
    let args = json!({"conversation": first["conversation"]});
    let why = error_text(call(&s, "image_improve", args).await);
    assert!(
        why.contains("models_get id qwen-image-2.1-omni-improve"),
        "{why}"
    );
}
