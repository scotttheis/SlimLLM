//! Phase 10.2 tests for persistent chat operations and mock-engine generation.

mod common;

use common::{Setup, call, setup};
use serde_json::{Value, json};
use slimllm_core::config::Config;

async fn saved_chat(setup: &Setup, messages: Value) -> String {
    let created = call(setup, "create_saved_chat", json!({"title":"Test chat"})).await;
    let id = created.structured_content.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut chat = call(setup, "get_saved_chat", json!({"id":id}))
        .await
        .structured_content
        .unwrap();
    chat["model"] = json!("mock-model");
    chat["messages"] = messages;
    let saved = call(setup, "save_saved_chat", json!({"chat":chat})).await;
    assert_eq!(saved.is_error, Some(false));
    id
}

#[tokio::test]
async fn send_saved_chat_appends_and_saves_a_mock_engine_answer() {
    let setup = setup(Config::default()).await;
    let id = saved_chat(&setup, json!([])).await;
    let sent = call(&setup, "send_saved_chat", json!({"id":id,"prompt":"hello"})).await;
    assert_eq!(sent.is_error, Some(false), "{sent:?}");
    assert_eq!(
        sent.structured_content.as_ref().unwrap()["answer"],
        "Hello from mock engine."
    );
    let chat = call(&setup, "get_saved_chat", json!({"id":id}))
        .await
        .structured_content
        .unwrap();
    assert_eq!(chat["messages"].as_array().unwrap().len(), 2);
    assert_eq!(chat["messages"][0]["role"], "user");
    assert_eq!(chat["messages"][1]["role"], "assistant");
    assert_eq!(chat["messages"][1]["content"], "Hello from mock engine.");
}

#[tokio::test]
async fn redo_saved_chat_replaces_the_last_answer_with_mock_engine_output() {
    let setup = setup(Config::default()).await;
    let id = saved_chat(
        &setup,
        json!([
            {"role":"user","content":"hello","time":"2026-11-18T00:00:00Z"},
            {"role":"assistant","content":"old answer","time":"2026-11-18T00:00:01Z"}
        ]),
    )
    .await;
    let redone = call(&setup, "redo_saved_chat", json!({"id":id})).await;
    assert_eq!(redone.is_error, Some(false), "{redone:?}");
    let chat = call(&setup, "get_saved_chat", json!({"id":id}))
        .await
        .structured_content
        .unwrap();
    assert_eq!(chat["messages"].as_array().unwrap().len(), 2);
    assert_eq!(chat["messages"][0]["content"], "hello");
    assert_eq!(chat["messages"][1]["content"], "Hello from mock engine.");
}

#[tokio::test]
async fn edit_saved_chat_message_changes_only_the_selected_message() {
    let setup = setup(Config::default()).await;
    let id = saved_chat(
        &setup,
        json!([
            {"role":"user","content":"before","time":"2026-11-18T00:00:00Z"},
            {"role":"assistant","content":"answer","time":"2026-11-18T00:00:01Z"}
        ]),
    )
    .await;
    let edited = call(
        &setup,
        "edit_saved_chat_message",
        json!({"id":id,"index":0,"content":"after"}),
    )
    .await;
    assert_eq!(edited.is_error, Some(false));
    let chat = call(&setup, "get_saved_chat", json!({"id":id}))
        .await
        .structured_content
        .unwrap();
    assert_eq!(chat["messages"][0]["content"], "after");
    assert_eq!(chat["messages"][1]["content"], "answer");
}

#[tokio::test]
async fn remove_saved_chat_turn_removes_the_selected_user_turn() {
    let setup = setup(Config::default()).await;
    let id = saved_chat(
        &setup,
        json!([
            {"role":"user","content":"first","time":"2026-11-18T00:00:00Z"},
            {"role":"assistant","content":"first answer","time":"2026-11-18T00:00:01Z"},
            {"role":"user","content":"second","time":"2026-11-18T00:00:02Z"},
            {"role":"assistant","content":"second answer","time":"2026-11-18T00:00:03Z"}
        ]),
    )
    .await;
    let removed = call(&setup, "remove_saved_chat_turn", json!({"id":id,"index":0})).await;
    assert_eq!(removed.is_error, Some(false));
    let chat = call(&setup, "get_saved_chat", json!({"id":id}))
        .await
        .structured_content
        .unwrap();
    assert_eq!(chat["messages"].as_array().unwrap().len(), 2);
    assert_eq!(chat["messages"][0]["content"], "second");
}

#[tokio::test]
async fn continue_saved_chat_appends_to_the_edited_answer() {
    let setup = setup(Config::default()).await;
    let id = saved_chat(
        &setup,
        json!([
            {"role":"user","content":"hello","time":"2026-11-18T00:00:00Z"},
            {"role":"assistant","content":"original","time":"2026-11-18T00:00:01Z"}
        ]),
    )
    .await;
    let edited = call(
        &setup,
        "edit_saved_chat_message",
        json!({"id":id,"index":1,"content":"PARAMS"}),
    )
    .await;
    assert_eq!(edited.is_error, Some(false));
    let continued = call(&setup, "continue_saved_chat", json!({"id":id})).await;
    assert_eq!(continued.is_error, Some(false), "{continued:?}");
    let chat = call(&setup, "get_saved_chat", json!({"id":id}))
        .await
        .structured_content
        .unwrap();
    assert_eq!(chat["messages"].as_array().unwrap().len(), 2);
    let text = chat["messages"][1]["content"].as_str().unwrap();
    let params: Value = serde_json::from_str(text.strip_prefix("PARAMS").unwrap()).unwrap();
    assert_eq!(params["continue_final_message"], "content");
    assert_eq!(params["add_generation_prompt"], false);
}

#[tokio::test]
async fn continue_saved_chat_answers_an_unanswered_question() {
    let setup = setup(Config::default()).await;
    let question = json!({"role":"user","content":"hello","time":"2026-11-18T00:00:00Z"});
    // The second chat was stopped before the answer's first word.
    let stopped = json!({"role":"assistant","content":"","time":"2026-11-18T00:00:01Z"});
    for messages in [json!([question]), json!([question, stopped])] {
        let id = saved_chat(&setup, messages).await;
        let continued = call(&setup, "continue_saved_chat", json!({"id":id})).await;
        assert_eq!(continued.is_error, Some(false), "{continued:?}");
        let chat = call(&setup, "get_saved_chat", json!({"id":id}))
            .await
            .structured_content
            .unwrap();
        assert_eq!(chat["messages"].as_array().unwrap().len(), 2);
        assert_eq!(chat["messages"][1]["content"], "Hello from mock engine.");
    }
}
