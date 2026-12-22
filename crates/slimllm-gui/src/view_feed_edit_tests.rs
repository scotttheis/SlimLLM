use eframe::egui;

use crate::state::Role;
use crate::view::tests::{frame, pointer, state};
use crate::view_input::input_id;

fn wheel_up(at: egui::Pos2, points: f32) -> egui::RawInput {
    let mut input = pointer(at, None);
    input.events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, points),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    });
    input
}

/// Opens a long message for editing and presses the mouse inside its box. Returns where the
/// press was and the box's id.
fn press_in_a_long_edit(
    ctx: &egui::Context,
    state: &mut crate::state::GuiState,
    role: Role,
    from_top: bool,
) -> (egui::Pos2, egui::Id) {
    let text: String = (0..300).map(|i| format!("line {i}\n")).collect();
    state.push(role, &text);
    state.editing = Some((state.lines.len() - 1, text));
    // The feed sticks to the bottom; `from_top` wheels back to the start of the message.
    for _ in 0..100 {
        let over = egui::pos2(600.0, 300.0);
        frame(
            ctx,
            state,
            if from_top {
                wheel_up(over, 500.0)
            } else {
                pointer(over, None)
            },
        );
    }
    let at = egui::pos2(600.0, 300.0);
    frame(ctx, state, pointer(at, Some(true)));
    frame(ctx, state, pointer(at, Some(false)));
    // Long enough that the next press is not a double click.
    for _ in 0..60 {
        frame(ctx, state, pointer(at, None));
    }
    let id = ctx.memory(|m| m.focused()).expect("the edit box has focus");
    let rect = ctx.read_response(id).expect("box drawn").rect;
    assert!(rect.height() > 800.0, "not the long edit box: {rect:?}");
    frame(ctx, state, pointer(at, Some(true)));
    (at, id)
}

fn selected(ctx: &egui::Context, id: egui::Id) -> usize {
    let state = egui::TextEdit::load_state(ctx, id).expect("box state");
    let range = state.cursor.char_range().expect("a selection");
    let [from, to] = range.sorted_cursors();
    usize::from(to.index) - usize::from(from.index)
}

/// Characters of "line N\n" that fit in more than one 800-point-high window.
const MORE_THAN_A_PAGE: usize = 1000;

#[test]
fn dragging_past_the_view_scrolls_and_keeps_selecting() {
    for role in [Role::User, Role::Assistant] {
        for down in [false, true] {
            let ctx = egui::Context::default();
            let mut state = state();
            let (at, id) = press_in_a_long_edit(&ctx, &mut state, role, down);
            // Hold the pointer still past the box: it must go on scrolling by itself.
            for _ in 0..200 {
                frame(
                    &ctx,
                    &mut state,
                    pointer(egui::pos2(at.x, if down { 798.0 } else { 2.0 }), None),
                );
            }
            let count = selected(&ctx, id);
            assert!(count > MORE_THAN_A_PAGE, "{role:?} down={down}: {count}");
        }
    }
}

#[test]
fn the_wheel_scrolls_while_selecting() {
    let ctx = egui::Context::default();
    let mut state = state();
    let (at, id) = press_in_a_long_edit(&ctx, &mut state, Role::Assistant, false);
    for _ in 0..100 {
        frame(&ctx, &mut state, wheel_up(at, 60.0));
    }
    let count = selected(&ctx, id);
    assert!(count > MORE_THAN_A_PAGE, "{count}");
}

#[test]
fn the_message_box_can_be_typed_in_while_an_edit_is_open() {
    for role in [Role::User, Role::Assistant] {
        let ctx = egui::Context::default();
        let mut state = state();
        state.push(role, "old text");
        state.editing = Some((state.lines.len() - 1, "old text".into()));
        for _ in 0..5 {
            frame(&ctx, &mut state, egui::RawInput::default());
        }
        let edit_box = ctx
            .memory(|m| m.focused())
            .expect("the edit box opens focused");
        assert_ne!(edit_box, input_id());

        let at = ctx.read_response(input_id()).expect("drawn").rect.center();
        for pressed in [None, Some(true), Some(false), None, None] {
            frame(&ctx, &mut state, pointer(at, pressed));
        }
        let mut typing = pointer(at, None);
        typing.events.push(egui::Event::Text("hello".into()));
        frame(&ctx, &mut state, typing);
        frame(&ctx, &mut state, pointer(at, None));

        assert_eq!(state.input, "hello", "{role:?}");
        let edit = state.editing.as_ref().expect("the edit stays open");
        assert_eq!(edit.1, "old text");
    }
}

#[test]
fn leaving_the_chat_closes_the_open_edit() {
    let mut state = state();
    state.push(Role::User, "a question");
    state.editing = Some((state.lines.len() - 1, "changed".into()));
    state.new_chat();
    assert!(state.editing.is_none());

    state.editing = Some((0, "changed".into()));
    state.open_chat(slimllm_core::chats::Chat::new());
    assert!(state.editing.is_none());
}
