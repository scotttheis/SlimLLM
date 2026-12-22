//! Reply handling without a server.

use slimllm_core::chat::{Finish, StreamEvent};

use crate::state::{Action, GuiState, Reply, Role};
use crate::view::tests::state;

fn send(state: &mut GuiState, text: &str) -> u64 {
    state.input = text.into();
    match state.submit() {
        Some(Action::Send(out)) => out.id,
        other => panic!("expected Send, got {other:?}"),
    }
}

fn content(text: &str) -> Reply {
    Reply::Event(StreamEvent::Content(text.into()))
}

fn done(reason: &str) -> Reply {
    Reply::Event(StreamEvent::Done(Finish {
        finish_reason: Some(reason.into()),
        tokens_per_sec: Some(10.0),
    }))
}

#[test]
fn empty_input_and_busy_state_send_nothing() {
    let mut state = state();
    state.input = "  \n ".into();
    assert!(state.submit().is_none());
    let id = send(&mut state, "hi");
    state.input = "next".into();
    assert!(state.submit().is_none(), "one answer at a time");
    assert_eq!(state.input, "next");
    state.on_reply(id, done("stop"));
    assert!(state.submit().is_some());
}

#[test]
fn late_events_from_a_cancelled_request_are_ignored() {
    let mut state = state();
    let first = send(&mut state, "one");
    state.on_reply(first, content("par"));
    state.cancel();
    let second = send(&mut state, "two");
    state.on_reply(first, content("LATE"));
    state.on_reply(first, done("stop"));
    assert_eq!(state.streaming, Some(second));
    state.on_reply(second, content("ok"));
    state.on_reply(second, done("stop"));
    let texts: Vec<&str> = state.lines.iter().map(|l| l.text.as_str()).collect();
    assert!(!texts.iter().any(|t| t.contains("LATE")));
    assert_eq!(texts[texts.len() - 1], "ok");
}

#[test]
fn cancel_before_any_text_puts_the_question_back() {
    let mut state = state();
    send(&mut state, "question");
    state.cancel();
    assert_eq!(state.input, "question");
    assert_eq!(state.lines.last().unwrap().text, "Cancelled.");
    assert!(state.lines.iter().all(|l| l.role != Role::User));
    assert!(state.history().is_empty());
}

#[test]
fn a_cut_off_answer_is_reported() {
    let mut state = state();
    let id = send(&mut state, "long");
    state.on_reply(id, content("abc"));
    state.on_reply(id, done("length"));
    assert!(state.lines.last().unwrap().text.contains("cut off"));
    assert_eq!(state.tokens_per_sec, Some(10.0));
    assert!(state.status_text().contains("10.0 tok/s"));
}

#[test]
fn text_typed_while_answering_is_kept_when_the_question_comes_back() {
    let mut state = state();
    let id = send(&mut state, "question");
    state.input = "next thought".into();
    state.on_reply(id, Reply::Failed("down".into()));
    assert_eq!(state.input, "question\nnext thought");
}
