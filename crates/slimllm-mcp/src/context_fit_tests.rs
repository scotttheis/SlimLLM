use slimllm_core::client::ClientSettings;

use super::*;

fn message(role: &str, length: usize) -> WireMessage {
    WireMessage::new(role, "x".repeat(length))
}

fn work(rounds: usize) -> Vec<WireMessage> {
    let mut messages = vec![
        WireMessage::new("system", "rules"),
        WireMessage::new("user", "fix the bug"),
    ];
    for _ in 0..rounds {
        messages.push(message("assistant", 30));
        messages.push(message("tool", 3_000));
    }
    messages
}

#[test]
fn the_newest_messages_are_kept_whole_and_start_at_a_call() {
    let messages = work(6);
    // 2500 tokens hold two rounds of about 1010 tokens.
    let from = split(&messages, 2_500).unwrap();
    assert_eq!(messages.len() - from, 4);
    assert_eq!(messages[from].role, "assistant");
}

#[test]
fn a_huge_last_round_is_summarized_too_and_a_fresh_request_is_left_alone() {
    let messages = work(2);
    assert_eq!(split(&messages, 10), Some(messages.len()));
    assert_eq!(split(&work(0), 10), None);
}

#[test]
fn the_rebuilt_chat_keeps_the_system_prompt_request_and_recent_work() {
    let messages = work(3);
    let new = rebuilt(&messages, messages.len() - 2, "Read main.rs.");
    assert_eq!(new.len(), 4);
    assert_eq!(new[0].content, "rules");
    assert!(new[1].content.starts_with("fix the bug"));
    assert!(new[1].content.contains("Read main.rs.") && new[1].content.contains("Continue"));
    assert_eq!(&new[2..], &messages[messages.len() - 2..]);
    // Compacting again keeps the request once, not the old note.
    let again = rebuilt(&new, new.len(), "More done.");
    assert!(again[1].content.starts_with("fix the bug"));
    assert!(!again[1].content.contains("Read main.rs."));
}

#[test]
fn a_new_question_stays_as_the_user_wrote_it() {
    let mut messages = work(2);
    messages.push(WireMessage::new("assistant", "done"));
    messages.push(WireMessage::new("user", "now the docs"));
    let new = rebuilt(&messages, messages.len() - 1, "Fixed it.");
    let roles: Vec<&str> = new.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"]);
    assert_eq!(new[3].content, "now the docs");
}

#[tokio::test]
async fn with_nothing_to_summarize_the_model_is_not_asked() {
    // A server that is never there: asking it would be an error.
    let client = ChatClient::new(&ClientSettings {
        base_url: "http://127.0.0.1:1".into(),
        api_key: None,
        model: None,
    })
    .unwrap();
    let mut request = ChatRequest {
        messages: work(0),
        ..ChatRequest::default()
    };
    assert!(!compact(&client, &mut request, 100).await.unwrap());
    assert_eq!(request.messages, work(0));
}

#[test]
fn the_estimate_counts_calls_and_tools() {
    let mut request = ChatRequest {
        messages: vec![message("user", 300)],
        ..ChatRequest::default()
    };
    assert_eq!(estimate_tokens(&request), 100);
    request
        .params
        .insert("tools".into(), "b".repeat(298).into());
    assert_eq!(estimate_tokens(&request), 200);
}
