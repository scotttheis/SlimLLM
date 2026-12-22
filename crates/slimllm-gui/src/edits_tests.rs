//! 8.14 acceptance: chat edits against the mock engine and `mock-mcp`, saved to real files.

use slimllm_core::chats::{ChatStore, JsonChatStore};

use crate::backend::tests::ask;
use crate::state::{Action, Role};
use crate::tools::tests::{answer_all, entry, setup};

fn tool_count(state: &crate::state::GuiState) -> usize {
    state.lines.iter().filter(|l| l.tool.is_some()).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn redo_and_remove_handle_tool_turns_and_the_saved_chat_still_works() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Box::new(JsonChatStore::new(tmp.path()));
    let (mut state, mut backend, _logs) = setup(vec![entry("mock", &[])], store).await;
    ask(&mut state, &mut backend, "hello");
    answer_all(&mut state, &mut backend, &[]).await;
    ask(&mut state, &mut backend, r#"CALL mock__echo {"text":"hi"}"#);
    // The Assistant uses apps without asking.
    assert_eq!(answer_all(&mut state, &mut backend, &[]).await, 0);
    assert_eq!(tool_count(&state), 1);

    // Nothing can be edited while an answer streams.
    ask(&mut state, &mut backend, "SLOW");
    let before = state.lines.len();
    assert!(state.redo_line(before - 1).is_none());
    state.remove_line(before - 1);
    assert_eq!(state.lines.len(), before);
    let stop = state.stop().unwrap();
    backend.perform(&mut state, stop);
    state.input.clear();
    while state
        .lines
        .last()
        .is_some_and(|l| l.role != Role::Assistant)
    {
        state.lines.pop();
    }

    // Redo the tool turn: its call and result go, the question is sent again and the
    // tool is used again.
    let last = state.lines.len() - 1;
    let redo = state.redo_line(last).expect("redo sends");
    assert_eq!(tool_count(&state), 0);
    backend.perform(&mut state, redo);
    answer_all(&mut state, &mut backend, &[]).await;
    assert_eq!(tool_count(&state), 1);
    let answer = state.lines.last().unwrap();
    assert!(answer.text.starts_with("Tool result: "), "{}", answer.text);
    let text = answer.text.clone();
    state.lines.pop();
    let resume = state.resume_chat().expect("resume from tool results");
    backend.perform(&mut state, resume);
    assert_eq!(answer_all(&mut state, &mut backend, &[]).await, 0);
    assert_eq!(tool_count(&state), 1);
    assert_eq!(state.lines.last().unwrap().text, text);
    state.continue_line(state.lines.len() - 1).unwrap();
    state.cancel();
    assert_eq!(tool_count(&state), 1);
    assert_eq!(state.lines[state.lines.len() - 2].text, text);
    assert!(state.input.is_empty());

    // Remove the tool turn's question: the whole turn goes, the question comes back.
    let question = state
        .lines
        .iter()
        .rposition(|l| l.role == Role::User)
        .unwrap();
    state.remove_line(question);
    assert_eq!(tool_count(&state), 0);
    assert_eq!(state.input, r#"CALL mock__echo {"text":"hi"}"#);
    state.input.clear();

    // The edited chat is saved, reopened, and accepted by the engine.
    backend.save(&mut state);
    let saved = JsonChatStore::new(tmp.path()).load(&state.chat.id).unwrap();
    assert_eq!(saved.messages.len(), 2);
    assert!(saved.messages.iter().all(|m| m.tool_calls.is_empty()));
    let id = state.chat.id.clone();
    let new = state.new_chat().unwrap();
    backend.perform(&mut state, new);
    let open = state.open(&id).unwrap();
    backend.perform(&mut state, open);
    ask(&mut state, &mut backend, "COUNT");
    answer_all(&mut state, &mut backend, &[]).await;
    assert_eq!(state.lines.last().unwrap().text, "messages: 3");
    backend.shutdown_mcp_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn continue_appends_to_the_saved_edit_in_the_same_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Box::new(JsonChatStore::new(tmp.path()));
    let (mut state, mut backend, _logs) = setup(vec![entry("mock", &[])], store).await;
    ask(&mut state, &mut backend, "first");
    answer_all(&mut state, &mut backend, &[]).await;
    let earlier_answer = state.lines.len() - 1;
    ask(&mut state, &mut backend, "second");
    answer_all(&mut state, &mut backend, &[]).await;
    let answer = state.lines.len() - 1;

    assert!(state.continue_line(earlier_answer).is_none());
    state.begin_edit_line(answer);
    state.editing.as_mut().unwrap().1 = "PARAMS".into();
    assert!(state.continue_line(answer).is_none());
    state.finish_edit_answer(true);
    state.push(Role::Info, "Cancelled.");

    let action = state.continue_line(answer).unwrap();
    backend.perform(&mut state, action);
    answer_all(&mut state, &mut backend, &[]).await;
    assert_eq!(state.lines.len(), answer + 1);
    let (prefix, params) = state.lines[answer].text.split_at("PARAMS".len());
    assert_eq!(prefix, "PARAMS");
    let params: serde_json::Value = serde_json::from_str(params).unwrap();
    assert_eq!(params["continue_final_message"], "content");
    assert_eq!(params["add_generation_prompt"], false);
    backend.save(&mut state);
    let saved = JsonChatStore::new(tmp.path()).load(&state.chat.id).unwrap();
    assert_eq!(
        saved.messages.last().unwrap().content,
        state.lines[answer].text
    );
    backend.shutdown_mcp_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edited_answer_is_sent_and_edit_and_resend_replaces_the_turn() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Box::new(JsonChatStore::new(tmp.path()));
    let (mut state, mut backend, _logs) = setup(vec![entry("mock", &[])], store).await;
    ask(&mut state, &mut backend, "first");
    answer_all(&mut state, &mut backend, &[]).await;
    // Without the Assistant: its instructions would be one more message in the request.
    state.switches.assistant = false;

    // Edit the answer in place: the next request carries the edited text.
    state.begin_edit_line(state.lines.len() - 1);
    state.editing.as_mut().unwrap().1 = "EDITED ANSWER".into();
    state.finish_edit_answer(true);
    state.input = "second".into();
    let Some(Action::Send(out)) = state.submit() else {
        panic!("no request");
    };
    let sent: Vec<&str> = out
        .request
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(sent, ["first", "EDITED ANSWER", "second"]);
    backend.perform(&mut state, Action::Send(out));
    answer_all(&mut state, &mut backend, &[]).await;

    // Edit the last prompt and resend: it goes back into the input box, the old pair goes.
    let question = state
        .lines
        .iter()
        .rposition(|l| l.role == Role::User)
        .unwrap();
    let kept = question;
    state.remove_line(question);
    assert_eq!(state.input, "second");
    assert_eq!(state.lines.len(), kept);
    state.input = "COUNT".into();
    let send = state.submit().unwrap();
    backend.perform(&mut state, send);
    answer_all(&mut state, &mut backend, &[]).await;
    assert_eq!(state.lines.last().unwrap().text, "messages: 3");

    // Saved and reloaded as edited.
    backend.save(&mut state);
    let saved = JsonChatStore::new(tmp.path()).load(&state.chat.id).unwrap();
    let texts: Vec<&str> = saved.messages.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(texts, ["first", "EDITED ANSWER", "COUNT", "messages: 3"]);
    backend.shutdown_mcp_async().await;
}
