use eframe::egui;
use slimllm_core::chat_tools::Switch;

use crate::state::{Action, GuiState, Outgoing, Role, Tool};
use crate::tool_switch::tool_id;
use crate::view::tests::{frame, pointer, sized, state};
use crate::view_switches::{assistant_button_id, rename_id};

fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) {
    for _ in 0..8 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(id)
        .unwrap_or_else(|| panic!("{id:?} is not drawn"))
        .rect
        .center();
    for down in [None, Some(true), Some(false), None] {
        frame(ctx, state, pointer(at, down));
    }
}

fn send(state: &mut GuiState, text: &str) -> Outgoing {
    state.input = text.into();
    let sent = state.submit();
    state.streaming = None;
    match sent {
        Some(Action::Send(outgoing)) => outgoing,
        other => panic!("expected a request, got {other:?}"),
    }
}

fn mentions_computer(outgoing: &Outgoing) -> bool {
    let messages = &outgoing.request.messages;
    messages
        .iter()
        .any(|m| m.role == "system" && m.content.contains("computer__"))
}

#[test]
fn only_messages_sent_from_the_tab_get_full_access() {
    let mut state = state();
    state.select_tool(Tool::Assistant);
    let off = send(&mut state, "off");
    assert!(off.assistant.is_none() && !mentions_computer(&off));

    state.switches.assistant = true;
    let on = send(&mut state, "on");
    assert!(on.assistant.is_some() && mentions_computer(&on));

    for tool in [Tool::Chat, Tool::Images] {
        state.select_tool(tool);
        let elsewhere = send(&mut state, "elsewhere");
        assert!(elsewhere.assistant.is_none(), "{tool:?}");
        assert!(!mentions_computer(&elsewhere), "{tool:?}");
    }
    assert!(state.switches.assistant, "leaving the tab keeps the switch");
}

#[test]
fn the_tab_shows_chats_conversation_and_has_the_button() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.push(Role::User, "keep this line");
    state.input = "keep this input".into();
    frame(&ctx, &mut state, sized(1280.0, 800.0));
    assert!(
        ctx.read_response(assistant_button_id()).is_none(),
        "the button is not in Chat"
    );

    click(&ctx, &mut state, tool_id(Tool::Assistant));
    assert_eq!(state.tool, Tool::Assistant);
    assert_eq!(state.lines.last().unwrap().text, "keep this line");
    assert_eq!(state.input, "keep this input");

    click(&ctx, &mut state, assistant_button_id());
    assert!(state.switches.assistant);
    click(&ctx, &mut state, assistant_button_id());
    assert!(!state.switches.assistant);
    click(&ctx, &mut state, rename_id());
    assert_eq!(state.switches.renaming.as_deref(), Some("Assistant"));
}

#[test]
fn switching_it_on_over_mcp_opens_the_tab_and_off_stays_put() {
    let mut state = state();
    state.apply_switch(Switch {
        md: None,
        assistant: Some(true),
    });
    assert_eq!(state.tool, Tool::Assistant);
    assert!(state.full_access());

    state.select_tool(Tool::Chat);
    state.apply_switch(Switch {
        md: None,
        assistant: Some(false),
    });
    assert_eq!(state.tool, Tool::Chat);
    assert!(!state.switches.assistant);
}

#[test]
fn a_name_equal_to_another_tab_still_opens_the_right_one() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.switches.tools.rename_assistant("Chat");
    click(&ctx, &mut state, tool_id(Tool::Assistant));
    assert_eq!(state.tool, Tool::Assistant);
    click(&ctx, &mut state, tool_id(Tool::Chat));
    assert_eq!(state.tool, Tool::Chat);
}

#[test]
fn the_tab_comes_first_and_has_no_cli_button() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.can_open_cli = true;
    let cli = crate::view_side::cli_button_id();
    frame(&ctx, &mut state, sized(1280.0, 800.0));
    let left = |ctx: &egui::Context, tool| ctx.read_response(tool_id(tool)).unwrap().rect.left();
    assert!(left(&ctx, Tool::Assistant) < left(&ctx, Tool::Chat));
    assert!(ctx.read_response(cli).is_some(), "Chat keeps it");
    click(&ctx, &mut state, tool_id(Tool::Assistant));
    frame(&ctx, &mut state, sized(1280.0, 800.0));
    frame(&ctx, &mut state, sized(1280.0, 800.0));
    assert!(ctx.read_response(cli).is_none());
}

#[test]
fn the_agents_file_button_is_called_background_only_here() {
    let mut state = state();
    assert_eq!(state.md_label(), ".MD");
    state.select_tool(Tool::Assistant);
    assert_eq!(state.md_label(), "Background");
}
