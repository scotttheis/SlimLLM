use slimllm_core::chat::Finish;

use super::*;

fn app() -> App {
    App::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: Some("m".into()),
    })
}

fn press(app: &mut App, code: KeyCode) -> Action {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

/// Types `text`, presses Enter and returns the request id.
fn send(app: &mut App, text: &str) -> u64 {
    type_text(app, text);
    match press(app, KeyCode::Enter) {
        Action::Send(out) => out.id,
        other => panic!("expected Send, got {other:?}"),
    }
}

fn content(text: &str) -> Reply {
    Reply::Event(StreamEvent::Content(text.into()))
}

fn done(speed: Option<f64>, reason: &str) -> Reply {
    Reply::Event(StreamEvent::Done(Finish {
        finish_reason: Some(reason.into()),
        tokens_per_sec: speed,
    }))
}

#[test]
fn typing_and_editing() {
    let mut app = app();
    type_text(&mut app, "hllo");
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Right);
    type_text(&mut app, "e");
    assert_eq!((app.input.as_str(), app.cursor), ("hello", 2));
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Delete);
    assert_eq!(app.input, "ell");
    app.input.clear();
    app.cursor = 0;
    type_text(&mut app, "größe→");
    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Backspace);
    assert_eq!(app.input, "gröe");
}

#[test]
fn a_full_exchange_builds_the_history() {
    let mut app = app();
    type_text(&mut app, "  ");
    assert!(matches!(press(&mut app, KeyCode::Enter), Action::None));
    app.input.clear();
    app.cursor = 0;

    type_text(&mut app, "hi");
    let Action::Send(out) = press(&mut app, KeyCode::Enter) else {
        panic!("expected Send");
    };
    assert_eq!(out.request.model.as_deref(), Some("m"));
    assert_eq!(out.request.messages, [WireMessage::new("user", "hi")]);
    assert!(app.input.is_empty() && app.streaming == Some(out.id));

    // The text already written stays in history before the added message.
    app.on_reply(out.id, content("Hel"));
    type_text(&mut app, "next");
    let Action::Interject(text) = press(&mut app, KeyCode::Enter) else {
        panic!("expected Interject");
    };
    assert_eq!(text, "next");
    app.interjection_queued(text.clone());
    app.apply_interjection(text, false);
    assert!(app.input.is_empty());
    app.on_reply(out.id, content("lo"));
    app.on_reply(out.id, done(Some(99.0), "stop"));
    assert_eq!(app.streaming, None);
    assert_eq!(app.tokens_per_sec, Some(99.0));
    assert_eq!(
        app.history(),
        [
            WireMessage::new("user", "hi"),
            WireMessage::new("assistant", "Hel"),
            WireMessage::new("user", "next"),
            WireMessage::new("assistant", "lo"),
        ]
    );

    type_text(&mut app, "again");
    let Action::Send(out) = press(&mut app, KeyCode::Enter) else {
        panic!("expected Send");
    };
    assert_eq!(
        out.request.messages,
        [
            WireMessage::new("user", "hi"),
            WireMessage::new("assistant", "Hel"),
            WireMessage::new("user", "next"),
            WireMessage::new("assistant", "lo"),
            WireMessage::new("user", "again"),
        ],
        "info lines are never sent"
    );
}

#[test]
fn esc_cancels_while_streaming_and_quits_when_idle() {
    let mut app = app();
    let id = send(&mut app, "q1");
    assert!(matches!(press(&mut app, KeyCode::Esc), Action::Cancel));
    app.cancel();
    // No answer text arrived: the question returns to the input box for a retry.
    assert_eq!(app.input, "q1");
    assert!(app.history().is_empty());
    // A late event from the cancelled request is ignored.
    app.on_reply(id, content("late"));
    assert!(app.lines.iter().all(|l| !l.text.contains("late")));

    app.input.clear();
    app.cursor = 0;
    let id = send(&mut app, "q2");
    app.on_reply(id, content("partial"));
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(matches!(app.handle_key(ctrl_c), Action::Cancel));
    app.cancel();
    assert_eq!(app.history().len(), 2, "a partial answer is kept");
    assert!(app.input.is_empty(), "Ctrl-C must not type a 'c'");

    assert!(matches!(press(&mut app, KeyCode::Esc), Action::Quit));
    assert!(matches!(app.handle_key(ctrl_c), Action::Quit));
}

#[test]
fn errors_and_cut_off_answers_are_reported() {
    let mut app = app();
    let id = send(&mut app, "q");
    app.on_reply(id, Reply::Failed("server answered 401".into()));
    assert_eq!(app.streaming, None);
    assert_eq!(app.input, "q");
    assert!(app.lines.last().unwrap().text.contains("401"));

    let id = send(&mut app, "");
    app.on_reply(id, Reply::ModelChosen("auto".into()));
    app.on_reply(id, content("x"));
    app.on_reply(id, done(None, "length"));
    assert_eq!(app.settings.model.as_deref(), Some("auto"));
    assert!(app.lines.last().unwrap().text.contains("cut off"));
}

#[test]
fn paging_is_clamped() {
    let mut app = app();
    app.view.set(ChatView {
        height: 10,
        max_scroll: 25,
    });
    press(&mut app, KeyCode::PageUp);
    assert_eq!(app.scroll_back, 9);
    for _ in 0..5 {
        press(&mut app, KeyCode::PageUp);
    }
    assert_eq!(app.scroll_back, 25);
    press(&mut app, KeyCode::PageDown);
    assert_eq!(app.scroll_back, 16);
    for _ in 0..5 {
        press(&mut app, KeyCode::PageDown);
    }
    assert_eq!(app.scroll_back, 0);
}

#[test]
fn key_releases_are_ignored() {
    let mut app = app();
    let mut release = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
    release.kind = KeyEventKind::Release;
    assert!(matches!(app.handle_key(release), Action::None));
    assert!(app.input.is_empty());
}

fn model(id: &str, status: &str) -> ModelEntry {
    ModelEntry {
        id: id.into(),
        status: Some(status.into()),
        size_bytes: None,
    }
}

fn ctrl(app: &mut App, c: char) -> Action {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
}

#[test]
fn picker_lists_models_and_sets_the_chosen_one() {
    let mut app = app();
    assert!(matches!(ctrl(&mut app, 'o'), Action::FetchModels));
    assert!(app.picker.as_ref().unwrap().models.is_none());
    // Typing goes to the picker, not the input box.
    press(&mut app, KeyCode::Char('x'));
    assert_eq!(app.input, "");
    app.on_reply(
        0,
        Reply::Models(Ok(vec![
            model("a", "loaded"),
            model("m", "unloaded"),
            model("z", "unloaded"),
        ])),
    );
    // The current model ("m") is preselected.
    assert_eq!(app.picker.as_ref().unwrap().selected, 1);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.picker.as_ref().unwrap().selected, 2);
    press(&mut app, KeyCode::Enter);
    assert!(app.picker.is_none());
    assert_eq!(app.settings.model.as_deref(), Some("z"));
    assert_eq!(app.model_status.as_deref(), Some("unloaded"));
    assert!(
        app.lines
            .last()
            .unwrap()
            .text
            .contains("loads it with the next message")
    );
    // The next request names the chosen model.
    type_text(&mut app, "hi");
    match press(&mut app, KeyCode::Enter) {
        Action::Send(out) => assert_eq!(out.request.model.as_deref(), Some("z")),
        other => panic!("expected Send, got {other:?}"),
    }
}

#[test]
fn picker_esc_closes_without_change_and_errors_are_kept() {
    let mut app = app();
    ctrl(&mut app, 'o');
    app.on_reply(0, Reply::Models(Err("cannot reach the engine".into())));
    let picker = app.picker.as_ref().unwrap();
    assert_eq!(picker.error.as_deref(), Some("cannot reach the engine"));
    press(&mut app, KeyCode::Enter); // nothing to choose
    assert!(app.picker.is_some());
    assert!(matches!(
        press(&mut app, KeyCode::Char('r')),
        Action::FetchModels
    ));
    assert!(matches!(press(&mut app, KeyCode::Esc), Action::None));
    assert!(app.picker.is_none());
    assert_eq!(app.settings.model.as_deref(), Some("m"));
}

#[test]
fn loading_status_is_followed_until_text_arrives() {
    let mut app = app();
    assert!(!app.wants_model_status());
    let id = send(&mut app, "hi");
    // Waiting for the first token: the router may be loading the model.
    assert!(app.wants_model_status());
    app.on_reply(0, Reply::Models(Ok(vec![model("m", "loading")])));
    assert_eq!(app.model_status.as_deref(), Some("loading"));
    app.on_reply(id, content("Hi"));
    assert_eq!(app.model_status.as_deref(), Some("loaded"));
    assert!(!app.wants_model_status());
}

#[test]
fn question_mark_opens_help_only_in_an_empty_input() {
    let mut app = app();
    press(&mut app, KeyCode::Char('?'));
    assert_eq!(app.help, Some(0));
    // Keys scroll or close the help; nothing is typed.
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('x'));
    assert_eq!((app.help, app.input.as_str()), (Some(1), ""));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.help, None);
    type_text(&mut app, "why?");
    assert_eq!((app.help, app.input.as_str()), (None, "why?"));
    press(&mut app, KeyCode::F(1));
    assert_eq!(app.help, Some(0));
    press(&mut app, KeyCode::F(1));
    assert_eq!(app.help, None);
}
