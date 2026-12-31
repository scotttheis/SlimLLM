use slimllm_core::chat_tools::{self, ChatTools, Switch};
use slimllm_core::chats::Chat;

use crate::avatar_state::closet::tests::home;
use crate::avatar_state::tests::settle;
use crate::context::ContextUse;
use crate::state::{Action, GuiState, Outgoing, Role};
use crate::view::tests::state;

fn with_file(text: &str) -> (tempfile::TempDir, GuiState) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("AGENTS.md");
    std::fs::write(&file, text).unwrap();
    ChatTools {
        agents_file: Some(file),
        assistant_name: None,
    }
    .save(dir.path())
    .unwrap();
    let mut state = state();
    state.load_chat_tools(dir.path().to_path_buf(), dir.path().to_path_buf());
    (dir, state)
}

fn send(state: &mut GuiState, text: &str) -> Option<Outgoing> {
    state.input = text.into();
    match state.submit()? {
        Action::Send(outgoing) => Some(outgoing),
        other => panic!("expected a request, got {other:?}"),
    }
}

fn system(outgoing: &Outgoing) -> String {
    outgoing
        .request
        .messages
        .iter()
        .find(|m| m.role == "system")
        .map(|m| m.content.clone())
        .unwrap_or_default()
}

#[test]
fn without_a_file_the_first_click_asks_for_one() {
    let mut state = state();
    assert!(matches!(state.md_clicked(), Some(Action::PickAgentsFile)));
    assert!(!state.switches.md);
}

#[test]
fn lit_sends_the_file_fresh_and_unlit_sends_nothing() {
    let (dir, mut state) = with_file("Say pear.");
    assert!(!state.switches.md, "off until clicked");
    assert!(system(&send(&mut state, "one").unwrap()).is_empty());
    state.streaming = None;

    assert!(state.md_clicked().is_none());
    let outgoing = send(&mut state, "two").unwrap();
    assert!(system(&outgoing).contains("Say pear."));
    state.streaming = None;

    std::fs::write(dir.path().join("AGENTS.md"), "Say plum.").unwrap();
    assert!(system(&send(&mut state, "three").unwrap()).contains("Say plum."));
    state.streaming = None;
    assert!(
        state.lines.iter().all(|l| !l.text.contains("Say p")),
        "the file's text is not part of the chat"
    );

    state.md_clicked();
    assert!(system(&send(&mut state, "four").unwrap()).is_empty());
}

#[test]
fn a_new_or_reopened_chat_starts_with_both_off() {
    let (_dir, mut state) = with_file("x");
    state.md_clicked();
    state.switches.assistant = true;
    state.start_new_chat();
    assert!(!state.switches.md && !state.switches.assistant);
    state.md_clicked();
    state.switches.assistant = true;
    state.open_chat(Chat::new());
    assert!(!state.switches.md && !state.switches.assistant);
}

#[test]
fn a_missing_file_is_said_plainly_and_the_text_stays() {
    let (dir, mut state) = with_file("x");
    state.md_clicked();
    std::fs::remove_file(dir.path().join("AGENTS.md")).unwrap();
    assert!(send(&mut state, "hello").is_none());
    assert_eq!(state.input, "hello");
    assert!(!state.switches.md);
    let last = &state.lines.last().unwrap().text;
    assert!(last.contains("not there any more"), "{last}");
    assert!(send(&mut state, "hello").is_some(), "the next try goes out");
}

#[test]
fn a_file_too_big_for_the_model_is_refused_before_sending() {
    let (_dir, mut state) = with_file(&"word ".repeat(2000));
    state.context.measured = Some(ContextUse {
        used: 0,
        size: 1000,
    });
    state.md_clicked();
    assert!(send(&mut state, "hello").is_none());
    assert!(!state.switches.md);
    let last = &state.lines.last().unwrap();
    assert_eq!(last.role, Role::Info);
    assert!(last.text.contains("too big"), "{}", last.text);
}

#[test]
fn assistant_asks_for_computer_tools_and_says_where_it_works() {
    let (dir, mut state) = with_file("x");
    state.switches.assistant = true;
    state.select_tool(crate::state::Tool::Assistant);
    let outgoing = send(&mut state, "hi").unwrap();
    assert_eq!(outgoing.assistant.as_deref(), Some(dir.path()));
    assert!(system(&outgoing).contains("computer__"));
}

#[test]
fn the_clothes_switch_nothing_in_the_instructions() {
    let (dir, kora, _) = home();
    let mut state = state();
    state.load_chat_tools(dir.path().to_path_buf(), dir.path().to_path_buf());
    state.select_tool(crate::state::Tool::Assistant);
    state.avatar.show_once(&kora.to_string_lossy());
    settle(&mut state.avatar_view, &kora);
    let before = state.switch_instructions().unwrap();
    assert!(before.contains("Outfits: Everyday"), "{before}");
    state.avatar_view.wear("Yoga").unwrap();
    assert_eq!(state.switch_instructions().unwrap(), before);

    let bare = dir.path().join("Bare.vrm");
    std::fs::copy(&kora, &bare).unwrap();
    state.avatar.show_once(&bare.to_string_lossy());
    settle(&mut state.avatar_view, &bare);
    let none = state.switch_instructions().unwrap();
    assert!(!none.contains("avatar_outfit"), "{none}");
}

#[test]
fn forgetting_and_renaming_are_saved() {
    let (dir, mut state) = with_file("x");
    state.md_clicked();
    state.forget_agents_file();
    assert!(!state.switches.md);
    state.switches.renaming = Some("Jarvis".into());
    state.finish_rename_assistant(true);
    let saved = ChatTools::load(dir.path());
    assert_eq!(saved.agents_file, None);
    assert_eq!(saved.assistant_label(), "Jarvis");
}

#[test]
fn a_switch_asked_for_over_mcp_is_applied_but_an_old_one_is_not() {
    let (dir, mut state) = with_file("x");
    state.apply_switch(Switch {
        md: Some(true),
        assistant: Some(true),
        anonymous: None,
    });
    assert!(state.switches.md && state.switches.assistant);

    let request = Switch {
        md: None,
        assistant: Some(true),
        anonymous: None,
    };
    chat_tools::request_switch(dir.path(), request).unwrap();
    state.load_chat_tools(dir.path().to_path_buf(), dir.path().to_path_buf());
    assert_eq!(chat_tools::take_switch_request(dir.path()), None);
}
