use eframe::egui;

use super::*;
use crate::view::tests::{frame, sized, state};
use crate::view_input::input_id;

fn edit(action: EditAction, enabled: bool) -> Item {
    Item::Edit { action, enabled }
}

#[test]
fn without_suggestions_the_menu_is_the_edit_rows() {
    use EditAction::*;
    assert_eq!(
        items(None, false, true, false),
        [
            edit(Cut, false),
            edit(Copy, false),
            edit(Paste, true),
            edit(SelectAll, false),
            edit(Undo, false),
        ]
    );
    assert_eq!(
        items(None, true, false, true),
        [
            edit(Cut, true),
            edit(Copy, true),
            edit(Paste, true),
            edit(SelectAll, true),
            edit(Undo, true),
        ]
    );
}

#[test]
fn suggestions_stay_on_top_of_the_edit_rows() {
    let words = ["Receive".to_owned()];
    let rows = items(Some(&words), false, false, false);
    assert_eq!(
        rows[..4],
        [
            Item::Suggestion("Receive".into()),
            Item::Separator,
            Item::AddToDictionary,
            Item::Separator,
        ]
    );
    assert_eq!(rows[4..], items(None, false, false, false));
    assert_eq!(
        items(Some(&[]), false, false, false)[0],
        Item::NoSuggestions
    );
}

fn selection(ctx: &egui::Context) -> Option<std::ops::Range<usize>> {
    let range = TextEditState::load(ctx, input_id())?.cursor.char_range()?;
    let range = range.as_sorted_char_range();
    Some(range.start.0..range.end.0)
}

#[test]
fn select_all_then_a_right_click_on_it_keeps_the_selection() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.input = "Some words here".into();
    for _ in 0..4 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    apply(&ctx, input_id(), &mut state.input, EditAction::SelectAll);
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert_eq!(selection(&ctx), Some(0..15));

    let rect = ctx.read_response(input_id()).expect("input box").rect;
    let pos = egui::pos2(rect.left() + 12.0, rect.top() + 9.0);
    for pressed in [true, false] {
        let mut input = sized(1200.0, 800.0);
        input.events.push(egui::Event::PointerMoved(pos));
        input.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        frame(&ctx, &mut state, input);
    }
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert_eq!(selection(&ctx), Some(0..15));
    let input = ctx.read_response(input_id()).unwrap();
    let menu = egui::Popup::context_menu(&input).get_id();
    assert!(ctx.memory(|m| m.area_rect(menu)).is_some(), "menu is open");
}

#[test]
fn undo_takes_back_the_latest_change() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.input = "first".into();
    for _ in 0..4 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let mut typed = sized(1200.0, 800.0);
    typed.events.push(egui::Event::Text(" second".into()));
    frame(&ctx, &mut state, typed);
    assert_ne!(state.input, "first");
    apply(&ctx, input_id(), &mut state.input, EditAction::Undo);
    assert_eq!(state.input, "first");
}
