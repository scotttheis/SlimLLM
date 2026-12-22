//! spell_check and add_spelling_word through the MCP protocol (Rule 17).

use serde_json::json;
use slimllm_core::config::Config;
mod common;
use common::{call, setup};

#[tokio::test]
async fn spell_check_reports_words_offsets_and_suggestions() {
    let setup = setup(Config::default()).await;
    let text = "Café: I recieve teh `cargo fmtt` mesage";
    let result = call(
        &setup,
        "spell_check",
        json!({"text": text, "max_suggestions": 3}),
    )
    .await;
    assert_eq!(result.is_error, Some(false), "{:?}", result.content);
    let found = result.structured_content.unwrap();
    assert_eq!(found["count"], 3);
    let words: Vec<&str> = found["misspelled"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["word"].as_str().unwrap())
        .collect();
    assert_eq!(words, ["recieve", "teh", "mesage"]);
    // Offsets count characters, so "é" counts once.
    let first = &found["misspelled"][0];
    let chars: Vec<char> = text.chars().collect();
    let (start, end) = (
        first["start"].as_u64().unwrap() as usize,
        first["end"].as_u64().unwrap() as usize,
    );
    assert_eq!(chars[start..end].iter().collect::<String>(), "recieve");
    assert_eq!(first["suggestions"][0], "receive");
    assert!(first["suggestions"].as_array().unwrap().len() <= 3);

    let clean = call(&setup, "spell_check", json!({"text": "All fine here."})).await;
    assert_eq!(clean.structured_content.unwrap()["count"], 0);
    let none = call(
        &setup,
        "spell_check",
        json!({"text": "teh", "max_suggestions": 0}),
    )
    .await;
    assert_eq!(
        none.structured_content.unwrap()["misspelled"][0]["suggestions"],
        json!([])
    );
    let long = call(&setup, "spell_check", json!({"text": "a".repeat(200_001)})).await;
    assert_eq!(long.is_error, Some(true));
}

#[tokio::test]
async fn an_added_word_is_accepted_and_saved_for_the_desktop_app() {
    let setup = setup(Config::default()).await;
    let before = call(&setup, "spell_check", json!({"text": "Ollamo runs"})).await;
    assert_eq!(before.structured_content.unwrap()["count"], 1);

    let added = call(&setup, "add_spelling_word", json!({"word": "Ollamo"})).await;
    assert_eq!(added.structured_content.unwrap()["added"], true);
    let again = call(&setup, "add_spelling_word", json!({"word": "ollamo"})).await;
    assert_eq!(again.structured_content.unwrap()["added"], false);
    let after = call(&setup, "spell_check", json!({"text": "Ollamo runs"})).await;
    assert_eq!(after.structured_content.unwrap()["count"], 0);

    let file = setup
        ._tmp
        .path()
        .join("data")
        .join(slimllm_core::spell::USER_WORDS_FILE);
    assert_eq!(std::fs::read_to_string(file).unwrap().trim(), "Ollamo");

    let bad = call(&setup, "add_spelling_word", json!({"word": "two words"})).await;
    assert_eq!(bad.is_error, Some(true));
}
