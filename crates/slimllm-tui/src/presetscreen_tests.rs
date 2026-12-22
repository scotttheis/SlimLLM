use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;
use slimllm_core::client::ClientSettings;

use crate::app::{Action, App};

fn app() -> App {
    App::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: Some("m".into()),
    })
}

fn key(app: &mut App, code: KeyCode) -> Action {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ctrl_p(app: &mut App) {
    app.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
    assert!(app.preset_screen.is_some());
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, KeyCode::Char(c));
    }
}

/// Sends a question and returns the request body.
fn request_body(app: &mut App) -> serde_json::Value {
    type_text(app, "hi");
    match key(app, KeyCode::Enter) {
        Action::Send(out) => out.request.body(),
        other => panic!("expected Send, got {other:?}"),
    }
}

#[test]
fn a_chosen_system_prompt_shapes_the_request() {
    let mut app = app();
    let body = request_body(&mut app);
    assert!(body.get("temperature").is_none());
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    app.streaming = None;

    // Row 1 = "assistant".
    ctrl_p(&mut app);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert!(app.preset_screen.is_none());
    assert!(app.dirty);
    let prompt = app
        .presets
        .system_prompt("assistant")
        .unwrap()
        .prompt
        .clone();
    assert_eq!(app.chat.system_prompt.as_deref(), Some(prompt.as_str()));

    app.lines.truncate(1);
    let body = request_body(&mut app);
    assert_eq!(
        body["messages"][0],
        json!({"role": "system", "content": prompt})
    );
    assert_eq!(body["messages"][1]["role"], "user");
    app.streaming = None;

    // "(none)" clears it.
    ctrl_p(&mut app);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.chat.system_prompt, None);
}

#[test]
fn new_edit_and_delete_entries() {
    let mut app = app();
    ctrl_p(&mut app);
    key(&mut app, KeyCode::Char('n'));
    type_text(&mut app, "pirate");
    key(&mut app, KeyCode::Tab);
    type_text(&mut app, "Talks like a pirate");
    key(&mut app, KeyCode::Tab);
    type_text(&mut app, "You are a pirate.");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::SavePresets));
    assert_eq!(
        app.presets.system_prompt("pirate").unwrap().prompt,
        "You are a pirate."
    );

    // A duplicate name is refused.
    key(&mut app, KeyCode::Char('n'));
    type_text(&mut app, "pirate");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::None));
    let error = app.preset_screen.as_ref().unwrap().error.clone();
    assert!(error.unwrap().contains("already used"));
    key(&mut app, KeyCode::Esc);

    // Row 2 = "pirate": rename it.
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char('e'));
    type_text(&mut app, "2");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::SavePresets));
    assert!(app.presets.system_prompt("pirate2").is_some());
    assert_eq!(app.presets.system_prompts.len(), 2);

    // Delete needs `y`.
    key(&mut app, KeyCode::Char('d'));
    assert!(matches!(key(&mut app, KeyCode::Char('n')), Action::None));
    assert_eq!(app.presets.system_prompts.len(), 2);
    key(&mut app, KeyCode::Char('d'));
    assert!(matches!(
        key(&mut app, KeyCode::Char('y')),
        Action::SavePresets
    ));
    assert_eq!(app.presets.system_prompts.len(), 1);
}
