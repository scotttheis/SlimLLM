use std::sync::OnceLock;

use eframe::egui;
use slimllm_core::spell::{Misspelling, Speller};

use super::*;
use crate::view::tests::{frame, sized, state};
use crate::view_input::input_id;

fn shared() -> &'static Speller {
    static SPELLER: OnceLock<Speller> = OnceLock::new();
    SPELLER.get_or_init(|| Speller::load(None))
}

/// Where to point at the first word of the message box. The window's first frames still
/// move it, so let it settle and read its place right before pointing.
fn first_word_of_input(ctx: &egui::Context, state: &mut crate::state::GuiState) -> egui::Pos2 {
    for _ in 0..4 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
    let rect = ctx.read_response(input_id()).expect("input box").rect;
    egui::pos2(rect.left() + 12.0, rect.top() + 9.0)
}

fn click(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::RawInput {
    let mut input = sized(1200.0, 800.0);
    input.events.push(egui::Event::PointerMoved(pos));
    input.events.push(egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
    input
}

#[test]
fn a_suggestion_replaces_only_the_word_it_was_made_for() {
    let word = Misspelling {
        start: 4,
        end: 8,
        word: "helo".into(),
    };
    let mut text = "say helo now".to_owned();
    assert!(replace(&mut text, &word, "hello"));
    assert_eq!(text, "say hello now");
    // The text changed while the menu was open: leave it alone.
    let mut changed = "say hi now".to_owned();
    assert!(!replace(&mut changed, &word, "hello"));
    assert_eq!(changed, "say hi now");
}

#[test]
fn right_click_on_a_misspelled_word_offers_suggestions_that_replace_it() {
    let ctx = egui::Context::default();
    let mut state = state();
    let tmp = tempfile::tempdir().unwrap();
    state.spelling = Spelling::ready(Speller::load(Some(&tmp.path().join("words.txt"))));
    state.input = "Recieve this".into();
    // Over the first letters of "Recieve".
    let at = first_word_of_input(&ctx, &mut state);
    frame(
        &ctx,
        &mut state,
        click(at, egui::PointerButton::Secondary, true),
    );
    frame(
        &ctx,
        &mut state,
        click(at, egui::PointerButton::Secondary, false),
    );
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    let menu_id = input_id().with("spelling-menu");
    let target = ctx
        .data(|d| d.get_temp::<Target>(menu_id))
        .expect("the menu is for the word under the pointer");
    assert_eq!(target.word.word, "Recieve");
    assert_eq!(
        target.suggestions.first().map(String::as_str),
        Some("Receive")
    );

    // The menu's first entry is the best suggestion; ask egui where the menu was drawn.
    let input = ctx.read_response(input_id()).unwrap();
    let menu = egui::Popup::context_menu(&input).get_id();
    let area = ctx.memory(|m| m.area_rect(menu)).expect("the menu is open");
    let first = area.left_top() + egui::vec2(24.0, 16.0);
    frame(
        &ctx,
        &mut state,
        click(first, egui::PointerButton::Primary, true),
    );
    frame(
        &ctx,
        &mut state,
        click(first, egui::PointerButton::Primary, false),
    );
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert_eq!(state.input, "Receive this");
    assert!(ctx.data(|d| d.get_temp::<Target>(menu_id)).is_none());
}

#[test]
fn right_click_on_a_correct_word_offers_no_spelling_rows() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.spelling = Spelling::ready(Speller::load(None));
    state.input = "Fine words".into();
    let at = first_word_of_input(&ctx, &mut state);
    frame(
        &ctx,
        &mut state,
        click(at, egui::PointerButton::Secondary, true),
    );
    frame(
        &ctx,
        &mut state,
        click(at, egui::PointerButton::Secondary, false),
    );
    assert!(
        ctx.data(|d| d.get_temp::<Target>(input_id().with("spelling-menu")))
            .is_none()
    );
    assert_eq!(state.input, "Fine words");
}

#[test]
fn long_wrapped_text_and_the_edit_box_draw_with_underlines() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.spelling = Spelling::ready(Speller::load(None));
    state.input = "Thiss is a verry long mesage ".repeat(40);
    state.push(crate::state::Role::User, "Helo there");
    state.editing = Some((state.lines.len() - 1, "Helo thier, wrods".into()));
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(800.0, 600.0));
    }
    assert_eq!(shared().check("Helo thier, wrods").len(), 3);
}

#[test]
fn the_boxes_work_before_the_dictionary_is_ready() {
    let ctx = egui::Context::default();
    let mut state = state();
    assert!(state.spelling.get().is_none());
    state.input = "Recieve".into();
    for _ in 0..2 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    assert_eq!(state.input, "Recieve");
}

#[test]
fn the_picture_box_marks_mistakes_too() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.spelling = Spelling::ready(Speller::load(None));
    state.select_tool(crate::state::Tool::Images);
    state.image.input = "Recieve this".into();
    let id = crate::image_view::input_id();
    for _ in 0..4 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let rect = ctx.read_response(id).expect("picture box").rect;
    let at = egui::pos2(rect.left() + 12.0, rect.top() + 9.0);
    for pressed in [true, false] {
        frame(
            &ctx,
            &mut state,
            click(at, egui::PointerButton::Secondary, pressed),
        );
    }
    let target = ctx
        .data(|d| d.get_temp::<Target>(id.with("spelling-menu")))
        .expect("the menu is for the word under the pointer");
    assert_eq!(target.word.word, "Recieve");
}
