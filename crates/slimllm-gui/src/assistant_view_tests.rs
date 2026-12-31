use eframe::egui;
use slimllm_core::chat_tools::Switch;

use crate::state::{Action, GuiState, Outgoing, Role, Tool};
use crate::tool_switch::tool_id;
use crate::view::tests::{frame, pointer, sized, state};
use crate::view_switches::{assistant_button_id, md_button_id, name_id};
use crate::view_tools::internet_button_id;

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
    let rect = |id| ctx.read_response(id).unwrap().rect;
    let (internet, button, background) = (
        rect(internet_button_id()),
        rect(assistant_button_id()),
        rect(md_button_id()),
    );
    assert!(internet.right() < button.left() && button.right() < background.left());

    // Default's name field is in the personality's pane.
    state.avatar.personas.open = true;
    // The name is typed in its field and kept when the field is left.
    click(&ctx, &mut state, name_id());
    let typed = egui::RawInput {
        events: vec![egui::Event::Text(" Two".into())],
        ..sized(1280.0, 800.0)
    };
    frame(&ctx, &mut state, typed);
    assert!(state.switches.renaming.is_some());
    click(&ctx, &mut state, internet_button_id());
    assert_eq!(state.switches.renaming, None);
    assert!(state.switches.tools.assistant_label().contains("Two"));
}

#[test]
fn switching_it_on_over_mcp_opens_the_tab_and_off_stays_put() {
    let mut state = state();
    state.apply_switch(Switch {
        md: None,
        assistant: Some(true),
        anonymous: None,
    });
    assert_eq!(state.tool, Tool::Assistant);
    assert!(state.full_access());

    state.select_tool(Tool::Chat);
    state.apply_switch(Switch {
        md: None,
        assistant: Some(false),
        anonymous: None,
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
fn the_agents_file_button_is_called_agents_md_only_here() {
    let mut state = state();
    assert_eq!(state.md_label(), ".MD");
    state.select_tool(Tool::Assistant);
    assert_eq!(state.md_label(), "Agents.md");
}

#[test]
fn the_message_box_is_under_the_character() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.select_tool(Tool::Assistant);
    // A small window first: the pane gets its room back afterwards.
    frame(&ctx, &mut state, sized(500.0, 500.0));
    for _ in 0..30 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let rect = |id| ctx.read_response(id).unwrap().rect;
    let (text, frame_rect) = (
        rect(crate::view_input::input_id()),
        rect(crate::view_input::input_frame_id()),
    );
    assert!(text.width() > 200.0, "text: {text}");
    let feed = rect(crate::view::feed_id());
    assert!(feed.right() <= frame_rect.left(), "beside the chat");
    assert!(frame_rect.right() <= 1200.0 - crate::theme::RIGHT_MIN);
    assert!(frame_rect.bottom() <= 800.0 && frame_rect.top() > 500.0);

    // A chat once made very wide, in smaller windows: the box never reaches the settings.
    state.pane_widths.assistant_left = Some(1200.0);
    for width in [1400.0, 1000.0] {
        for _ in 0..30 {
            frame(&ctx, &mut state, sized(width, 700.0));
        }
        let frame_rect = ctx
            .read_response(crate::view_input::input_frame_id())
            .unwrap()
            .rect;
        let settings = width - crate::theme::RIGHT_MIN;
        assert!(frame_rect.right() <= settings, "{width}: {frame_rect}");
    }
}

#[test]
fn the_face_follows_the_answer() {
    use crate::state::Reply;
    use slimllm_avatar::Mood;
    use slimllm_core::chat::StreamEvent;
    let mut state = GuiState::new(slimllm_core::client::ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: None,
    });
    assert_eq!(state.mood(), Mood::Neutral);
    state.input = "hello".into();
    state.submit().expect("a message to send");
    let id = state.streaming.expect("streaming");
    assert_eq!(state.mood(), Mood::Thinking);
    state.on_reply(id, Reply::Event(StreamEvent::Content("Hi".into())));
    assert_eq!(state.mood(), Mood::Answering);
    state.on_reply(id, Reply::Failed("broke".into()));
    assert_eq!(state.mood(), Mood::Error);
}

#[test]
fn history_shows_the_saved_chats_in_the_left_pane_and_back() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.select_tool(Tool::Assistant);
    let button = crate::assistant_view::history_button_id();
    click(&ctx, &mut state, button);
    assert!(state.avatar.history_open);
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(crate::view_chats::clear_id()).is_some());
    let place = ctx.read_response(button).unwrap().rect;
    assert!(place.right() < 600.0, "in the left pane: {place}");

    click(&ctx, &mut state, button);
    assert!(!state.avatar.history_open);
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(crate::view_chats::clear_id()).is_none());
}
