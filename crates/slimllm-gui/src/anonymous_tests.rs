use super::*;
use crate::state::ChatLine;
use crate::tool::Tool;
use crate::view::tests::{frame, pointer, sized, state};

fn talk(state: &mut GuiState) {
    state.lines.push(ChatLine::new(Role::User, "my secret"));
    state.lines.push(ChatLine::new(Role::Assistant, "I see"));
    state.dirty = true;
}

#[test]
fn nothing_of_it_is_offered_for_saving_and_nothing_is_left() {
    let mut state = state();
    assert!(state.toggle_anonymous().is_some());
    assert!(state.anonymous);
    talk(&mut state);
    assert_eq!(state.take_save(), None);
    assert!(state.export_blocked().is_some());
    state.input = "half a thought".into();
    state.toggle_anonymous();
    assert!(!state.anonymous && state.input.is_empty() && state.forget_typing);
    let left: String = state.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(left, "New chat.");
    assert_eq!(state.take_save(), None);
    // The next chat is an ordinary one.
    talk(&mut state);
    assert!(state.take_save().is_some());
}

#[test]
fn a_new_or_opened_chat_ends_it() {
    let mut state = state();
    state.toggle_anonymous();
    talk(&mut state);
    state.new_chat();
    assert!(!state.anonymous);
    state.toggle_anonymous();
    talk(&mut state);
    state.open_chat(slimllm_core::chats::Chat::new());
    assert!(!state.anonymous);
    assert!(state.lines.iter().all(|l| !l.text.contains("secret")));
}

#[test]
fn a_summary_stays_anonymous_and_never_reaches_the_chat_after_it() {
    let mut state = state();
    state.toggle_anonymous();
    talk(&mut state);
    state.context.compacting = Some(7);
    state.on_compacted(7, Ok("a secret summary".into()));
    assert!(state.anonymous);
    state.dirty = true;
    assert_eq!(state.take_save(), None);

    // It arrives after the chat was closed.
    state.context.compacting = Some(8);
    state.new_chat();
    state.on_compacted(8, Ok("a secret summary".into()));
    assert!(state.lines.iter().all(|l| !l.text.contains("secret")));
}

#[test]
fn what_would_leave_a_trace_is_off() {
    let mut state = state();
    state.select_tool(Tool::Assistant);
    state.internet = true;
    state.toggle_anonymous();
    state.switches.assistant = true;
    assert!(!state.full_access());
    state.lines.push(ChatLine::new(Role::User, "hello"));
    let Action::Send(sent) = state.start_request() else {
        panic!("a request");
    };
    assert!(!sent.internet && sent.assistant.is_none() && !sent.picture);
    assert!(state.internet, "the choice itself stays for other chats");
}

#[test]
fn the_button_is_under_compact_and_switches() {
    for size in [[1200.0, 800.0], [700.0, 600.0]] {
        let ctx = eframe::egui::Context::default();
        let mut state = state();
        for _ in 0..4 {
            frame(&ctx, &mut state, sized(size[0], size[1]));
        }
        let place = ctx
            .read_response(crate::view_input::anonymous_id())
            .expect("the button")
            .rect;
        let typed = ctx
            .read_response(crate::view_input::input_frame_id())
            .unwrap()
            .rect;
        assert!(place.right() <= typed.left() || place.bottom() <= typed.top());
        for down in [None, Some(true), Some(false), None] {
            let mut input = pointer(place.center(), down);
            input.screen_rect = sized(size[0], size[1]).screen_rect;
            frame(&ctx, &mut state, input);
        }
        assert!(state.anonymous, "{size:?}");
    }
}
