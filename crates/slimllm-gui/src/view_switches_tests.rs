use eframe::egui;

use super::{call_title, md_button_id};
use crate::ribbon::RibbonTab;
use crate::state::{Action, GuiState};
use crate::view::tests::{frame, pointer, sized, state};
use crate::view_ribbon::{button_id, tab_id};

/// Draws, then clicks the centre of the widget registered under `id`.
fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) -> Vec<Action> {
    for _ in 0..8 {
        frame(ctx, state, sized(1200.0, 900.0));
    }
    let at = ctx
        .read_response(id)
        .unwrap_or_else(|| panic!("{id:?} is not drawn"))
        .rect
        .center();
    let mut actions = frame(ctx, state, pointer(at, None));
    actions.extend(frame(ctx, state, pointer(at, Some(true))));
    actions.extend(frame(ctx, state, pointer(at, Some(false))));
    actions.extend(frame(ctx, state, pointer(at, None)));
    actions
}

#[test]
fn the_md_button_asks_for_a_file_the_first_time() {
    let ctx = egui::Context::default();
    let mut state = state();
    let actions = click(&ctx, &mut state, md_button_id());
    assert!(
        actions.iter().any(|a| matches!(a, Action::PickAgentsFile)),
        "{actions:?}"
    );
}

#[test]
fn the_tools_menu_offers_change_and_forget() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.switches.tools.agents_file = Some("C:/agents.md".into());
    click(&ctx, &mut state, tab_id(RibbonTab::Tools));
    let actions = click(&ctx, &mut state, button_id("Change file\u{2026}"));
    assert!(
        actions.iter().any(|a| matches!(a, Action::PickAgentsFile)),
        "{actions:?}"
    );
    click(&ctx, &mut state, tab_id(RibbonTab::Tools));
    click(&ctx, &mut state, button_id("Forget file"));
    assert_eq!(state.switches.tools.agents_file, None);
}

#[test]
fn keep_loaded_is_in_the_tools_menu_and_takes_the_number_when_it_closes() {
    use crate::idle_unload::{Tab, box_id};
    let ctx = egui::Context::default();
    let mut state = state();
    frame(&ctx, &mut state, sized(1200.0, 900.0));
    let minutes = box_id(Tab::Chat);
    assert!(ctx.read_response(minutes).is_none(), "not in the right bar");
    click(&ctx, &mut state, tab_id(RibbonTab::Tools));
    click(&ctx, &mut state, minutes);
    assert!(ctx.memory(|m| m.has_focus(minutes)), "the menu stays open");
    let mut typed = sized(1200.0, 900.0);
    typed.events = vec![egui::Event::Text("5".into())];
    frame(&ctx, &mut state, typed);
    // A click beside the menu closes it.
    let beside = egui::pos2(600.0, 600.0);
    for down in [None, Some(true), Some(false), None] {
        frame(&ctx, &mut state, pointer(beside, down));
    }
    frame(&ctx, &mut state, sized(1200.0, 900.0));
    assert!(ctx.read_response(minutes).is_none(), "closed");
    assert!(
        [5, 50].contains(&state.idle.keep.chat),
        "{}",
        state.idle.keep.chat
    );
}

#[test]
fn a_tool_title_says_what_was_done_on_one_short_line() {
    assert_eq!(
        call_title("computer__run", r#"{"command":"dir\ndel x"}"#),
        "Ran: dir\u{2026}"
    );
    assert_eq!(
        call_title("computer__write_file", r#"{"path":"a.txt"}"#),
        "Wrote file: a.txt"
    );
    assert_eq!(
        call_title("apps__use_tool", r#"{"app":"draw","tool":"line"}"#),
        "draw__line"
    );
    assert_eq!(call_title("mock__echo", "{}"), "mock__echo");
    assert_eq!(
        call_title("avatar_outfit", r#"{"outfit":"Yoga"}"#),
        "Changed into: Yoga"
    );
    assert_eq!(call_title("avatar_outfit", "{}"), "Looked in the closet");
    let long = format!(r#"{{"command":"{}"}}"#, "x".repeat(200));
    assert!(call_title("computer__run", &long).chars().count() <= 61);
}
