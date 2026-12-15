//! 8.12 acceptance: tabs open, close and switch with real clicks, and each ribbon button
//! does what the button it replaces did.

use eframe::egui;

use super::{button_id, tab_id};
use crate::ribbon::{HelpPage, RibbonTab};
use crate::state::{Action, GuiState};
use crate::view::tests::{frame, pointer, sized, state};

/// Draws, then clicks the centre of the widget registered under `id`.
fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) -> Vec<Action> {
    for _ in 0..8 {
        frame(ctx, state, sized(1200.0, 800.0));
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
fn tabs_are_dropdowns() {
    let ctx = egui::Context::default();
    let mut state = state();
    for _ in 0..4 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    assert!(ctx.read_response(tab_id(RibbonTab::View)).is_some());
    assert!(ctx.read_response(tab_id(RibbonTab::Help)).is_some());
    assert!(
        ctx.read_response(tab_id(RibbonTab::Mcp)).is_none(),
        "no servers"
    );
    assert!(
        ctx.read_response(button_id("About")).is_none(),
        "menu closed"
    );
    // View opens a dropdown whose entries toggle the panels.
    click(&ctx, &mut state, tab_id(RibbonTab::View));
    assert!(ctx.read_response(button_id("Hide chat history")).is_some());
    click(&ctx, &mut state, button_id("Hide chat history"));
    assert!(!state.show_chats);
    click(&ctx, &mut state, tab_id(RibbonTab::View));
    click(&ctx, &mut state, button_id("Hide right bar"));
    assert!(!state.show_side);
    // Help > About opens its window.
    click(&ctx, &mut state, tab_id(RibbonTab::Help));
    click(&ctx, &mut state, button_id("About"));
    assert_eq!(state.ribbon.help, Some(HelpPage::About));
    frame(&ctx, &mut state, crate::view::tests::key(egui::Key::Escape));
    assert_eq!(state.ribbon.help, None);
}

#[test]
fn the_mcp_tab_opens_the_old_windows() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.tools.configured = true;
    state.tools.started = true;
    click(&ctx, &mut state, tab_id(RibbonTab::Mcp));
    // Servers and tools: the same as the old MCP button (window + refresh).
    let actions = click(&ctx, &mut state, button_id("Servers and tools"));
    assert!(state.tools.window);
    assert!(
        actions.iter().any(|a| matches!(a, Action::FetchMcp)),
        "{actions:?}"
    );
    state.tools.window = false;
    click(&ctx, &mut state, tab_id(RibbonTab::Mcp));
    click(&ctx, &mut state, button_id("Attach resource"));
    assert!(state.pick.is_some(), "resource picker opened");
    state.pick = None;
    click(&ctx, &mut state, tab_id(RibbonTab::Mcp));
    click(&ctx, &mut state, button_id("Insert prompt"));
    assert!(state.pick.is_some(), "prompt picker opened");
}

#[cfg(not(feature = "audio"))]
#[test]
fn the_audio_switch_is_absent_without_the_feature() {
    let ctx = egui::Context::default();
    let mut state = state();
    for _ in 0..2 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    assert!(
        ctx.read_response(egui::Id::unique(("tool-switch", "audio")))
            .is_none()
    );
}
