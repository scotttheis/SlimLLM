//! Chat list flow through the real JSON store: save, list, new, resume, rename, delete.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use slimllm_core::chat::{Finish, StreamEvent};
use slimllm_core::chats::{ChatStore, JsonChatStore};
use slimllm_core::client::ClientSettings;

use super::{chats_action, quit, save};
use crate::app::{Action, App, ChatsAction, Reply, Role};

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

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, KeyCode::Char(c));
    }
}

/// One question and its answer, then the loop's save step.
fn turn(app: &mut App, store: &JsonChatStore, question: &str, answer: &str) {
    type_text(app, question);
    let Action::Send(out) = key(app, KeyCode::Enter) else {
        panic!("expected Send")
    };
    app.on_reply(out.id, Reply::Event(StreamEvent::Content(answer.into())));
    app.on_reply(out.id, Reply::Event(StreamEvent::Done(Finish::default())));
    save(app, store);
}

/// Opens the list (Ctrl-L) and runs the loop's part.
fn open_list(app: &mut App, store: &JsonChatStore) {
    let action = app.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL));
    let Action::Chats(action) = action else {
        panic!("expected a chats action")
    };
    assert_eq!(action, ChatsAction::List);
    chats_action(app, store, action);
}

/// Moves the selection to the chat with this title.
fn select(app: &mut App, title: &str) {
    let screen = app.chat_list.as_mut().unwrap();
    let list = screen.list.as_ref().unwrap();
    let row = list.chats.iter().position(|c| c.title == title).unwrap();
    screen.selected = row + 1;
}

fn run(app: &mut App, store: &JsonChatStore, action: Action) {
    match action {
        Action::Chats(action) => chats_action(app, store, action),
        Action::None => {}
        other => panic!("unexpected {other:?}"),
    }
}

fn texts(app: &App) -> Vec<String> {
    app.lines
        .iter()
        .filter(|l| l.role != Role::Info)
        .map(|l| l.text.clone())
        .collect()
}

#[test]
fn new_resume_rename_and_delete() {
    let tmp = tempfile::tempdir().unwrap();
    let store = JsonChatStore::new(tmp.path());
    let mut app = app();

    // Nothing is saved before the first question.
    save(&mut app, &store);
    assert!(store.list().unwrap().chats.is_empty());

    turn(&mut app, &store, "What is Rust?", "A language.");
    let first_id = app.chat.id.clone();
    let saved = store.load(&first_id).unwrap();
    assert_eq!(saved.title, "What is Rust?");
    assert_eq!(saved.model.as_deref(), Some("m"));
    assert_eq!(saved.messages.len(), 2);
    assert_eq!(saved.messages[1].content, "A language.");

    // New chat from the list.
    open_list(&mut app, &store);
    assert_eq!(
        app.chat_list
            .as_ref()
            .unwrap()
            .list
            .as_ref()
            .unwrap()
            .chats
            .len(),
        1
    );
    key(&mut app, KeyCode::Char('n'));
    assert!(app.chat_list.is_none() && texts(&app).is_empty());
    assert_ne!(app.chat.id, first_id);
    turn(&mut app, &store, "Second", "Two.");
    let second_id = app.chat.id.clone();
    assert_eq!(store.list().unwrap().chats.len(), 2);

    // Resume the first chat and continue it; the history is sent and saved in place.
    open_list(&mut app, &store);
    select(&mut app, "What is Rust?");
    let action = key(&mut app, KeyCode::Enter);
    run(&mut app, &store, action);
    assert_eq!(app.chat.id, first_id);
    assert_eq!(texts(&app), ["What is Rust?", "A language."]);
    type_text(&mut app, "More?");
    let Action::Send(out) = key(&mut app, KeyCode::Enter) else {
        panic!("expected Send")
    };
    assert_eq!(out.request.messages.len(), 3);
    app.on_reply(out.id, Reply::Event(StreamEvent::Content("Yes.".into())));
    app.on_reply(out.id, Reply::Event(StreamEvent::Done(Finish::default())));
    save(&mut app, &store);
    assert_eq!(store.load(&first_id).unwrap().messages.len(), 4);

    // Rename the current chat and the other one.
    open_list(&mut app, &store);
    select(&mut app, "What is Rust?");
    key(&mut app, KeyCode::Char('r'));
    for _ in 0..20 {
        key(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "Rust talk");
    let action = key(&mut app, KeyCode::Enter);
    run(&mut app, &store, action);
    assert_eq!(app.chat.title, "Rust talk");
    assert_eq!(store.load(&first_id).unwrap().title, "Rust talk");
    select(&mut app, "Second");
    key(&mut app, KeyCode::Char('r'));
    type_text(&mut app, "!");
    let action = key(&mut app, KeyCode::Enter);
    run(&mut app, &store, action);
    assert_eq!(store.load(&second_id).unwrap().title, "Second!");

    // Delete needs `y`; another key keeps the chat.
    select(&mut app, "Second!");
    key(&mut app, KeyCode::Char('d'));
    let action = key(&mut app, KeyCode::Char('x'));
    run(&mut app, &store, action);
    assert_eq!(store.list().unwrap().chats.len(), 2);
    key(&mut app, KeyCode::Char('d'));
    let action = key(&mut app, KeyCode::Char('y'));
    run(&mut app, &store, action);
    assert_eq!(store.list().unwrap().chats.len(), 1);
    assert_eq!(
        app.chat_list
            .as_ref()
            .unwrap()
            .list
            .as_ref()
            .unwrap()
            .chats
            .len(),
        1
    );

    // Deleting the open chat starts a new one.
    select(&mut app, "Rust talk");
    key(&mut app, KeyCode::Char('d'));
    let action = key(&mut app, KeyCode::Char('y'));
    run(&mut app, &store, action);
    assert!(store.list().unwrap().chats.is_empty());
    assert_ne!(app.chat.id, first_id);
    assert!(texts(&app).is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(app.chat_list.is_none());
}

#[test]
fn switching_chats_waits_for_the_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let store = JsonChatStore::new(tmp.path());
    let mut app = app();
    turn(&mut app, &store, "one", "1");
    type_text(&mut app, "two");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::Send(_)));
    open_list(&mut app, &store);
    select(&mut app, "one");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::None));
    assert!(matches!(key(&mut app, KeyCode::Char('n')), Action::None));
    let screen = app.chat_list.as_ref().unwrap();
    assert!(
        screen
            .error
            .as_deref()
            .unwrap()
            .contains("Wait for the answer")
    );
}

#[test]
fn long_questions_make_short_titles_and_save_errors_are_shown() {
    let tmp = tempfile::tempdir().unwrap();
    // A file where the folder should be: saving fails.
    let blocked = tmp.path().join("chats");
    std::fs::write(&blocked, "x").unwrap();
    let store = JsonChatStore::new(&blocked);
    let mut app = app();
    turn(&mut app, &store, &"word ".repeat(20), "ok");
    assert_eq!(app.chat.title.chars().count(), 43);
    assert!(app.chat.title.ends_with("..."));
    let last = &app.lines.last().unwrap().text;
    assert!(last.starts_with("Could not save the chat"), "{last}");
}

#[test]
fn the_open_chat_is_not_deleted_while_it_is_answering() {
    let tmp = tempfile::tempdir().unwrap();
    let store = JsonChatStore::new(tmp.path());
    let mut app = app();
    turn(&mut app, &store, "one", "1");
    type_text(&mut app, "two");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::Send(_)));
    open_list(&mut app, &store);
    select(&mut app, "one");
    key(&mut app, KeyCode::Char('d'));
    assert!(matches!(key(&mut app, KeyCode::Char('y')), Action::None));
    assert!(texts(&app).iter().any(|t| t == "two"), "{:?}", texts(&app));
    let screen = app.chat_list.as_ref().unwrap();
    assert!(screen.error.is_some());
}

#[test]
fn quitting_during_an_answer_saves_what_arrived() {
    let tmp = tempfile::tempdir().unwrap();
    let store = JsonChatStore::new(tmp.path());
    let mut app = app();
    type_text(&mut app, "question");
    let Action::Send(out) = key(&mut app, KeyCode::Enter) else {
        panic!("expected Send")
    };
    app.on_reply(out.id, Reply::Event(StreamEvent::Content("half".into())));
    type_text(&mut app, "/exit");
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::Quit));
    quit(&mut app, &store);
    let id = store.list().unwrap().chats[0].id.clone();
    let saved = store.load(&id).unwrap();
    let contents: Vec<&str> = saved.messages.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(contents, ["question", "half"]);
}
