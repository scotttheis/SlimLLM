use slimllm_core::client::ClientSettings;

use super::*;

fn app() -> App {
    App::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: None,
    })
}

#[test]
fn compact_replaces_the_chat_with_the_summary() {
    let mut app = app();
    app.push(Role::User, "make a file");
    app.push(Role::Assistant, "made it");
    let old = app.chat.id.clone();
    let Action::Compact { id, request } = app.command("/compact") else {
        panic!("expected a compact request");
    };
    assert!(request.messages[1].content.contains("assistant: made it"));
    app.on_reply(id, Reply::Compacted(Ok("A file was made.".into())));
    assert!(app.streaming.is_none());
    assert_ne!(app.chat.id, old);
    let history = app.history();
    assert_eq!(history.len(), 2);
    assert!(history[0].content.contains("A file was made."));
}

#[test]
fn a_failed_or_cancelled_compact_keeps_the_chat() {
    let mut app = app();
    app.push(Role::User, "hi");
    app.push(Role::Assistant, "hello");
    let Action::Compact { id, .. } = app.command("/compact") else {
        panic!("expected a compact request");
    };
    app.on_reply(id, Reply::Compacted(Err("engine stopped".into())));
    assert_eq!(app.history().len(), 2);
    let Action::Compact { id, .. } = app.command("/compact") else {
        panic!("expected a compact request");
    };
    app.cancel();
    app.on_reply(id, Reply::Compacted(Ok("late".into())));
    assert_eq!(app.history()[0].content, "hi");
}

#[test]
fn an_empty_chat_has_nothing_to_compact() {
    let mut app = app();
    assert!(matches!(app.command("/compact"), Action::None));
}

#[test]
fn the_transcript_cuts_tool_output_and_drops_the_oldest_text() {
    let long = WireMessage::new("tool", "x".repeat(5000));
    let text = transcript(std::slice::from_ref(&long), 100_000);
    assert!(text.len() < 700 && text.contains("[cut]"));
    let messages = [
        WireMessage::new("user", "OLD".repeat(100)),
        WireMessage::new("user", "NEWEST"),
    ];
    let text = transcript(&messages, 50);
    assert!(text.starts_with("[earlier part left out]") && text.contains("NEWEST"));
}

#[test]
fn the_status_bar_shows_the_context_length() {
    let mut app = app();
    app.on_context(
        Ok(ContextUse {
            used: 7_900,
            size: 32_768,
        }),
        false,
    );
    let status = crate::ui::status_line(&app).to_string();
    assert!(status.contains("ctx 7.9k/32.8k (24%)"), "{status}");
}

#[test]
fn the_engines_count_replaces_the_text_count_for_that_chat_only() {
    let mut app = app();
    let measured = ContextUse {
        used: 10,
        size: 100,
    };
    app.on_context(Ok(measured), false);
    app.on_tokens(60);
    assert_eq!(app.context.unwrap().used, 60);
    app.on_context(Ok(measured), false);
    assert_eq!(app.context.unwrap().used, 60);
    app.start_new_chat();
    app.on_context(Ok(measured), false);
    assert_eq!(app.context.unwrap().used, 10);
}

#[test]
fn a_compacted_turn_continues_in_a_new_chat_and_keeps_the_full_one() {
    let mut app = app();
    app.push(Role::User, "long job");
    app.push(Role::Assistant, "working");
    app.dirty = true;
    let old = app.chat.id.clone();
    let outcome = slimllm_mcp::toolloop::LoopOutcome {
        compacted: Some(vec![
            WireMessage::new("user", "long job (summary)"),
            WireMessage::new("assistant", "done"),
        ]),
        ..Default::default()
    };
    app.finish_loop(outcome, Default::default());
    assert_ne!(app.chat.id, old);
    assert_eq!(app.history().len(), 2);
    assert_eq!(app.old_chat.as_ref().map(|c| c.id.clone()), Some(old));
}
