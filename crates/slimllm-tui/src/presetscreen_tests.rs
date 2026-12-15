use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;
use slimllm_core::client::ClientSettings;

use super::Tab;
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
fn chosen_preset_and_system_prompt_shape_the_request() {
    let mut app = app();
    let body = request_body(&mut app);
    assert!(body.get("temperature").is_none());
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    app.streaming = None;

    // Presets tab: row 2 = "precise" (defaults: balanced, precise, creative).
    ctrl_p(&mut app);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert!(app.preset_screen.is_none());
    assert_eq!(app.chat.preset.as_deref(), Some("precise"));
    assert!(app.dirty);

    // Prompts tab: row 1 = "assistant".
    ctrl_p(&mut app);
    key(&mut app, KeyCode::Tab);
    assert_eq!(app.preset_screen.as_ref().unwrap().tab, Tab::Prompts);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    let prompt = app
        .presets
        .system_prompt("assistant")
        .unwrap()
        .prompt
        .clone();
    assert_eq!(app.chat.system_prompt.as_deref(), Some(prompt.as_str()));

    app.lines.truncate(1);
    let body = request_body(&mut app);
    assert_eq!(body["temperature"], json!(0.2));
    assert_eq!(body["top_p"], json!(0.9));
    assert_eq!(
        body["messages"][0],
        json!({"role": "system", "content": prompt})
    );
    assert_eq!(body["messages"][1]["role"], "user");
    app.streaming = None;

    // "(none)" clears the preset.
    ctrl_p(&mut app);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.chat.preset, None);
}

#[test]
fn new_edit_and_delete_entries() {
    let mut app = app();
    ctrl_p(&mut app);
    // New preset with a bad number first: the error is shown and nothing is saved.
    key(&mut app, KeyCode::Char('n'));
    type_text(&mut app, "mine");
    key(&mut app, KeyCode::Down);
    type_text(&mut app, "hot");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::None));
    let screen = app.preset_screen.as_ref().unwrap();
    assert!(
        screen.error.as_deref().unwrap().contains("temperature"),
        "{screen:?}"
    );
    for _ in 0..3 {
        key(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "0.5");
    // Down to "stop" (8 fields below name): Up from name wraps to the last field.
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Up);
    type_text(&mut app, "END, ###");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::SavePresets));
    let mine = app.presets.preset("mine").unwrap();
    assert_eq!(mine.temperature, Some(0.5));
    assert_eq!(mine.stop, ["END", "###"]);
    assert_eq!(mine.top_p, None);

    // A duplicate name is refused.
    key(&mut app, KeyCode::Char('n'));
    type_text(&mut app, "mine");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::None));
    assert!(
        app.preset_screen
            .as_ref()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("already used")
    );
    key(&mut app, KeyCode::Esc);

    // Use "mine" (row 4), then rename it: the chat follows the new name.
    for _ in 0..4 {
        key(&mut app, KeyCode::Down);
    }
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.chat.preset.as_deref(), Some("mine"));
    ctrl_p(&mut app);
    for _ in 0..4 {
        key(&mut app, KeyCode::Down);
    }
    key(&mut app, KeyCode::Char('e'));
    type_text(&mut app, "2");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::SavePresets));
    assert_eq!(app.chat.preset.as_deref(), Some("mine2"));
    assert_eq!(app.presets.presets.len(), 4);

    // Delete needs `y`.
    key(&mut app, KeyCode::Char('d'));
    assert!(matches!(key(&mut app, KeyCode::Char('n')), Action::None));
    assert_eq!(app.presets.presets.len(), 4);
    key(&mut app, KeyCode::Char('d'));
    assert!(matches!(
        key(&mut app, KeyCode::Char('y')),
        Action::SavePresets
    ));
    assert_eq!(app.presets.presets.len(), 3);
    // The chat keeps the name, but a missing preset sends no settings.
    assert!(app.preset_params().is_empty());

    // New system prompt.
    key(&mut app, KeyCode::Tab);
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
}
