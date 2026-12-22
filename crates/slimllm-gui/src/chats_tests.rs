//! Saved chats with the real JSON store in a temporary folder.

use std::sync::Arc;

use slimllm_core::chat::{ToolCall, ToolFunction, WireMessage};
use slimllm_core::chats::{Chat, ChatMessage, ChatStore, JsonChatStore};
use slimllm_core::client::ClientSettings;
use tokio::runtime::Handle;

use crate::backend::Backend;
use crate::backend::tests::{ask, until};
use crate::state::{Action, GuiState, Role};

/// State + backend on the mock engine with chats stored in `dir`.
async fn setup(dir: &std::path::Path) -> (GuiState, Backend) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    let settings = ClientSettings {
        base_url: url,
        api_key: None,
        model: Some("mock-model".into()),
    };
    let store = Box::new(JsonChatStore::new(dir));
    let backend = Backend::new(Handle::current(), &settings, Arc::new(|| {}), store).unwrap();
    (GuiState::new(settings), backend)
}

fn perform(state: &mut GuiState, backend: &mut Backend, action: Option<Action>) {
    backend.perform(state, action.expect("an action"));
}

#[tokio::test(flavor = "multi_thread")]
async fn answers_are_saved_listed_reopened_renamed_and_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut state, mut backend) = setup(tmp.path()).await;
    // Nothing to save before the first question.
    backend.save(&mut state);
    assert!(
        JsonChatStore::new(tmp.path())
            .list()
            .unwrap()
            .chats
            .is_empty()
    );

    ask(
        &mut state,
        &mut backend,
        "What is the first question of this long chat?",
    );
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    backend.save(&mut state);
    let first_id = state.chat.id.clone();
    assert_eq!(state.chats.list.chats.len(), 1);
    assert_eq!(
        state.chats.list.chats[0].title,
        "What is the first question of this long ..."
    );
    let first_history = state.history();

    // A second chat, then back to the first one.
    let new = state.new_chat();
    perform(&mut state, &mut backend, new);
    assert_ne!(state.chat.id, first_id);
    ask(&mut state, &mut backend, "second");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    let open = state.open(&first_id);
    perform(&mut state, &mut backend, open);
    assert_eq!(state.chat.id, first_id);
    assert_eq!(state.history(), first_history);
    assert_eq!(
        state.chats.list.chats.len(),
        2,
        "the second chat was saved too"
    );
    assert!(state.open(&first_id).is_none(), "already open");

    // Rename the open chat; the file and the list follow.
    let rename = state.rename(first_id.clone(), "  Renamed  ".into());
    perform(&mut state, &mut backend, rename);
    backend.save(&mut state);
    let store = JsonChatStore::new(tmp.path());
    assert_eq!(store.load(&first_id).unwrap().title, "Renamed");
    assert!(state.chats.list.chats.iter().any(|c| c.title == "Renamed"));
    assert!(state.rename(first_id.clone(), "   ".into()).is_none());

    // Deleting the open chat starts a new one.
    let delete = state.delete(first_id.clone());
    perform(&mut state, &mut backend, delete);
    assert_ne!(state.chat.id, first_id);
    assert!(store.load(&first_id).is_err());
    assert_eq!(state.chats.list.chats.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_chats_waits_for_the_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut state, mut backend) = setup(tmp.path()).await;
    ask(&mut state, &mut backend, "SLOW");
    assert!(state.new_chat().is_none());
    assert!(state.open("20260101-000000-abcdef").is_none());
    assert!(state.chats.error.as_deref().unwrap().contains("Stop"));
    // Closing the window while it streams keeps the question and saves the chat.
    until(&mut state, &mut backend, |s| {
        s.lines.last().is_some_and(|l| !l.text.is_empty())
    })
    .await;
    backend.shutdown(&mut state);
    let saved = JsonChatStore::new(tmp.path()).load(&state.chat.id).unwrap();
    assert_eq!(saved.messages[0].content, "SLOW");
    assert_eq!(saved.messages[1].role, "assistant");
}

/// A chat with a tool call, as the TUI saves it (same core types and file format).
fn chat_with_tools() -> Chat {
    let mut chat = Chat::new();
    chat.title = "tools".into();
    chat.model = Some("mock-model-2".into());
    let call = ToolCall {
        id: "call_1".into(),
        kind: "function".into(),
        function: ToolFunction {
            name: "mock__echo".into(),
            arguments: r#"{"text":"hi"}"#.into(),
        },
    };
    let mut asked = ChatMessage::new("assistant", "");
    asked.tool_calls = vec![call];
    let mut result = ChatMessage::new("tool", "hi");
    result.tool_call_id = Some("call_1".into());
    chat.messages = vec![
        ChatMessage::new("user", "echo hi"),
        asked,
        result,
        ChatMessage::new("assistant", "It said hi."),
    ];
    chat
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_with_tool_calls_reopens_and_saves_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let store = JsonChatStore::new(tmp.path());
    let mut chat = chat_with_tools();
    store.save(&mut chat).unwrap();
    let wire: Vec<WireMessage> = chat.messages.iter().map(ChatMessage::to_wire).collect();

    let (mut state, mut backend) = setup(tmp.path()).await;
    let open = state.open(&chat.id);
    perform(&mut state, &mut backend, open);
    assert_eq!(
        state.history(),
        wire,
        "tool calls and results are paired again"
    );
    assert_eq!(state.settings.model.as_deref(), Some("mock-model-2"));
    let tool = state.lines.iter().find(|l| l.role == Role::Tool).unwrap();
    let block = tool.tool.as_ref().unwrap();
    assert_eq!(
        (block.name.as_str(), block.result.as_deref()),
        ("mock__echo", Some("hi"))
    );

    // Saving it again writes the same messages.
    state.dirty = true;
    backend.save(&mut state);
    let again = store.load(&chat.id).unwrap();
    let again: Vec<WireMessage> = again.messages.iter().map(ChatMessage::to_wire).collect();
    assert_eq!(again, wire);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_file_is_listed_as_a_problem() {
    let tmp = tempfile::tempdir().unwrap();
    let mut chat = chat_with_tools();
    JsonChatStore::new(tmp.path()).save(&mut chat).unwrap();
    std::fs::write(tmp.path().join("20260101-000000-abcdef.json"), "{ not json").unwrap();
    let (mut state, mut backend) = setup(tmp.path()).await;
    backend.perform(&mut state, Action::Chats(crate::chats::ChatsAction::List));
    assert_eq!(state.chats.list.chats.len(), 1);
    assert_eq!(state.chats.list.problems.len(), 1);
}

/// Task 8.16: Rename and Delete chosen from a chat's menu change the saved files.
#[tokio::test(flavor = "multi_thread")]
async fn the_chat_menu_renames_and_deletes_saved_chats() {
    use crate::chats::ChatMenu;
    let tmp = tempfile::tempdir().unwrap();
    let (mut state, mut backend) = setup(tmp.path()).await;
    ask(&mut state, &mut backend, "first question");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    backend.save(&mut state);
    let first = state.chat.id.clone();
    let action = state.new_chat();
    perform(&mut state, &mut backend, action);
    ask(&mut state, &mut backend, "second question");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    backend.save(&mut state);
    let second = state.chat.id.clone();
    assert_eq!(
        JsonChatStore::new(tmp.path()).list().unwrap().chats.len(),
        2
    );

    // Rename: the menu opens the editor, saving it renames the file's chat.
    assert!(
        state
            .chat_menu(&first, "first question", ChatMenu::Rename)
            .is_none()
    );
    assert_eq!(
        state.chats.renaming.as_ref().map(|r| r.0.as_str()),
        Some(first.as_str())
    );
    let (id, _) = state.chats.renaming.take().unwrap();
    let action = state.rename(id, "Renamed via menu".into());
    perform(&mut state, &mut backend, action);
    let titles: Vec<String> = JsonChatStore::new(tmp.path())
        .list()
        .unwrap()
        .chats
        .into_iter()
        .map(|c| c.title)
        .collect();
    assert!(
        titles.contains(&"Renamed via menu".to_owned()),
        "{titles:?}"
    );

    // Delete: the menu asks first; confirming removes the file.
    assert!(
        state
            .chat_menu(&first, "Renamed via menu", ChatMenu::Delete)
            .is_none()
    );
    assert_eq!(state.chats.confirm_delete.as_deref(), Some(first.as_str()));
    assert_eq!(
        JsonChatStore::new(tmp.path()).list().unwrap().chats.len(),
        2
    );
    let id = state.chats.confirm_delete.take().unwrap();
    let action = state.delete(id);
    perform(&mut state, &mut backend, action);
    let left = JsonChatStore::new(tmp.path()).list().unwrap().chats;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, second);
    // Open through the menu loads the other chat's action.
    assert!(state.chat_menu("other", "x", ChatMenu::Open).is_some());
}

/// Import: chats from any file are saved; one whose id is taken gets a new id and never
/// replaces the saved chat. A broken file is reported.
#[tokio::test(flavor = "multi_thread")]
async fn imported_chats_are_saved_without_replacing_existing_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut state, mut backend) = setup(tmp.path()).await;
    let store = JsonChatStore::new(tmp.path());
    let mut existing = Chat::new();
    existing.title = "Mine".into();
    existing.messages = vec![ChatMessage::new("user", "hello")];
    store.save(&mut existing).unwrap();

    let mut incoming = existing.clone();
    incoming.title = "From a file".into();
    state.on_import_picked(vec![incoming, Chat::new()], vec!["bad.json".into()]);
    assert!(
        state
            .import_message
            .as_deref()
            .unwrap()
            .contains("Imported 2")
    );
    backend.save(&mut state);

    let list = store.list().unwrap().chats;
    assert_eq!(list.len(), 3);
    assert_eq!(store.load(&existing.id).unwrap().title, "Mine");
    assert!(list.iter().any(|c| c.title == "From a file"));
    assert_eq!(state.chats.list.chats.len(), 3);
}

#[test]
fn the_rename_box_saves_on_enter_and_keeps_the_old_title_on_escape() {
    use eframe::egui;

    use crate::view::tests::{frame, sized, state};

    for (end, saved) in [(egui::Key::Enter, true), (egui::Key::Escape, false)] {
        let ctx = egui::Context::default();
        let mut state = state();
        state.chats.list.chats = vec![slimllm_core::chats::ChatSummary {
            id: "a".into(),
            title: "Lighthouse".into(),
            model: None,
            updated: "2026-12-11T09:00:00Z".into(),
            message_count: 1,
        }];
        state.chats.renaming = Some(("a".into(), "Lighthouse".into()));
        let press = |key| {
            let mut input = sized(1200.0, 800.0);
            input.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
            input
        };
        for _ in 0..4 {
            frame(&ctx, &mut state, sized(1200.0, 800.0));
        }
        let mut typing = sized(1200.0, 800.0);
        typing.events.push(egui::Event::Text("!".into()));
        frame(&ctx, &mut state, typing);
        let mut actions = frame(&ctx, &mut state, press(end));
        actions.extend(frame(&ctx, &mut state, sized(1200.0, 800.0)));
        assert!(state.chats.renaming.is_none());
        let renamed: Vec<_> = actions
            .iter()
            .filter_map(|a| match a {
                Action::Chats(crate::chats::ChatsAction::Rename { id, title }) => Some((id, title)),
                _ => None,
            })
            .collect();
        if saved {
            let [(id, title)] = renamed.as_slice() else {
                panic!("{renamed:?}");
            };
            assert_eq!(id.as_str(), "a");
            assert!(title.contains('!') && title.len() == 11, "{title}");
        } else {
            assert!(renamed.is_empty(), "{renamed:?}");
            assert_eq!(state.chats.list.chats[0].title, "Lighthouse");
        }
    }
}

#[test]
fn clear_history_deletes_every_listed_chat_and_starts_a_new_one() {
    let mut state = GuiState::new(ClientSettings {
        base_url: String::new(),
        api_key: None,
        model: None,
    });
    state.chats.list.chats = ["a", "b"]
        .map(|id| slimllm_core::chats::ChatSummary {
            id: id.into(),
            title: id.into(),
            updated: String::new(),
            message_count: 1,
            model: None,
        })
        .into();
    state.push(Role::User, "hello");
    let Some(Action::Chats(crate::chats::ChatsAction::DeleteAll(ids))) = state.clear_history()
    else {
        panic!("expected a delete of every chat");
    };
    assert_eq!(ids, ["a", "b"]);
    assert_eq!(state.lines.len(), 1, "only the new-chat notice is left");
    assert!(state.chat.messages.is_empty());
}
