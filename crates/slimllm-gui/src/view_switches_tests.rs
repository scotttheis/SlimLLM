use eframe::egui;

use super::{assistant_button_id, call_title, md_button_id, rename_id};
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
fn the_assistant_button_switches_and_has_a_rename_link() {
    let ctx = egui::Context::default();
    let mut state = state();
    click(&ctx, &mut state, assistant_button_id());
    assert!(state.switches.assistant);
    click(&ctx, &mut state, assistant_button_id());
    assert!(!state.switches.assistant);
    click(&ctx, &mut state, rename_id());
    assert_eq!(state.switches.renaming.as_deref(), Some("Assistant"));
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
    let long = format!(r#"{{"command":"{}"}}"#, "x".repeat(200));
    assert!(call_title("computer__run", &long).chars().count() <= 61);
}
