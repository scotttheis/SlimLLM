use eframe::egui;

use super::{attach_id, folder_id, halves, input_id, send_id, warning_id};
use crate::image_menu::{menu_item_id, status_id, tools_id};
use crate::image_state::ImageAction;
use crate::state::{Action, GuiState, Tool};
use crate::view::tests::{frame, pointer, sized, state};

fn images() -> GuiState {
    let mut state = state();
    state.image.enabled = true;
    state.select_tool(Tool::Images);
    state
}

fn settle(ctx: &egui::Context, state: &mut GuiState) {
    for _ in 0..4 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
}

/// Clicks the widget registered under `id` and returns the actions of those frames.
fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) -> Vec<Action> {
    settle(ctx, state);
    let at = ctx
        .read_response(id)
        .expect("widget is drawn")
        .rect
        .center();
    let mut actions = Vec::new();
    for pressed in [None, Some(true), Some(false), None] {
        actions.extend(frame(ctx, state, pointer(at, pressed)));
    }
    actions
}

fn enabled(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.read_response(id).expect("widget is drawn").enabled()
}

#[test]
fn image_view_empty_state_shows_the_prompt_box_and_a_disabled_send() {
    let ctx = egui::Context::default();
    let mut state = images();
    settle(&ctx, &mut state);
    assert!(ctx.read_response(input_id()).is_some());
    assert!(!enabled(&ctx, send_id()));
    assert!(click(&ctx, &mut state, send_id()).is_empty());
}

#[test]
fn image_view_typing_and_clicking_send_asks_to_send() {
    let ctx = egui::Context::default();
    let mut state = images();
    click(&ctx, &mut state, input_id());
    let mut typing = sized(1200.0, 800.0);
    typing
        .events
        .push(egui::Event::Text("a red bicycle".into()));
    frame(&ctx, &mut state, typing);
    assert_eq!(state.image.input, "a red bicycle");
    let actions = click(&ctx, &mut state, send_id());
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Image(ImageAction::Send)))
    );
}

#[test]
fn image_view_running_status_shows_stop_which_asks_to_stop() {
    let ctx = egui::Context::default();
    let mut state = images();
    state.image.status.state = slimllm_image::ops_types::State::Working;
    let actions = click(&ctx, &mut state, send_id());
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Image(ImageAction::Stop)))
    );
}

#[test]
fn image_view_three_attachments_disable_attach() {
    let ctx = egui::Context::default();
    let mut state = images();
    for name in ["a.png", "b.png"] {
        state.image.attached.push(name.into());
    }
    settle(&ctx, &mut state);
    assert!(enabled(&ctx, attach_id()));
    state.image.attached.push("c.png".into());
    settle(&ctx, &mut state);
    assert!(!enabled(&ctx, attach_id()));
    assert!(click(&ctx, &mut state, attach_id()).is_empty());
}

#[test]
fn image_view_folder_sits_in_the_left_bar_and_asks_to_open_it() {
    let ctx = egui::Context::default();
    let mut state = images();
    state.image.output = Some("pictures".into());
    let actions = click(&ctx, &mut state, folder_id());
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Image(ImageAction::OpenFolder)))
    );
    let rect = |id| ctx.read_response(id).expect("widget is drawn").rect;
    let (folder, clear) = (rect(folder_id()), rect(crate::image_list::clear_id()));
    assert!(folder.max.x <= clear.min.x, "{folder:?} {clear:?}");
    assert!((folder.center().y - clear.center().y).abs() < 1.0);
}

#[cfg(feature = "audio")]
#[test]
fn image_view_tool_switch_lists_images_when_enabled() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.image.enabled = true;
    click(&ctx, &mut state, crate::tool_switch::tool_id(Tool::Images));
    assert_eq!(state.tool, Tool::Images);
    click(&ctx, &mut state, crate::tool_switch::tool_id(Tool::Chat));
    assert_eq!(state.tool, Tool::Chat);
}

#[test]
fn image_view_halves_meet_at_the_centre() {
    let (left, right) = halves(1000.0, 24.0);
    assert_eq!((left.min, left.max), (24.0, 500.0));
    assert_eq!((right.min, right.max), (500.0, 976.0));
}

#[test]
fn image_view_halves_of_narrow_and_tiny_windows_are_never_negative() {
    for width in [200.0, 40.0, 10.0, 0.0, -5.0] {
        let (left, right) = halves(width, 24.0);
        assert!(left.span() >= 0.0 && right.span() >= 0.0, "{width}");
        assert_eq!(left.max, right.min, "{width}");
    }
}

#[test]
fn image_view_start_from_scratch_shows_only_when_the_chat_has_a_picture() {
    use slimllm_image::store_types::{Conversation, FORMAT_VERSION};
    let ctx = egui::Context::default();
    let mut state = images();
    settle(&ctx, &mut state);
    assert!(ctx.read_response(super::fresh_id()).is_none());

    let turn = serde_json::json!({
        "id": "t0001", "kind": "create", "prompt": "a fox", "created": "",
        "inputs": [], "size": {"width": 64, "height": 64}, "status": "done",
        "error": null, "made_with": null,
        "result": {"file": "pictures/t0001.png", "width": 64, "height": 64, "sha256": ""},
    });
    state.image.current = Some(Conversation {
        removed_up_to: 0,
        format_version: FORMAT_VERSION,
        revision: 1,
        id: "c".into(),
        title: "a fox".into(),
        created: String::new(),
        updated: String::new(),
        turns: vec![serde_json::from_value(turn).unwrap()],
    });
    assert!(!state.image.start_fresh);
    click(&ctx, &mut state, super::fresh_id());
    assert!(state.image.start_fresh);
}

fn asked(actions: &[Action], wanted: &ImageAction) -> bool {
    actions
        .iter()
        .any(|a| matches!(a, Action::Image(action) if action == wanted))
}

#[test]
fn image_view_first_folder_click_picks_and_later_ones_open() {
    let ctx = egui::Context::default();
    let mut state = images();
    let actions = click(&ctx, &mut state, folder_id());
    assert!(asked(&actions, &ImageAction::PickOutput));
    assert!(!asked(&actions, &ImageAction::OpenFolder));
    state.image.output = Some("pictures".into());
    let actions = click(&ctx, &mut state, folder_id());
    assert!(asked(&actions, &ImageAction::OpenFolder));
    assert!(!asked(&actions, &ImageAction::PickOutput));
}

#[test]
fn image_view_tools_items_ask_for_their_work() {
    let ctx = egui::Context::default();
    let mut state = images();
    let open = menu_item_id("Open Output folder");
    click(&ctx, &mut state, tools_id());
    settle(&ctx, &mut state);
    assert!(!enabled(&ctx, open));
    state.image.output = Some("pictures".into());
    settle(&ctx, &mut state);
    assert!(enabled(&ctx, open));
    let items = [
        ("Output folder…", ImageAction::PickOutput),
        ("Open Output folder", ImageAction::OpenFolder),
        ("Copy missing pictures now", ImageAction::CopyMissing),
    ];
    for (label, action) in items {
        // Choosing an item closes the menu.
        if label != "Output folder…" {
            click(&ctx, &mut state, tools_id());
        }
        let actions = click(&ctx, &mut state, menu_item_id(label));
        assert!(asked(&actions, &action), "{label}: {actions:?}");
    }
}

#[test]
fn image_view_showing_the_screen_retries_failed_copies_once() {
    let ctx = egui::Context::default();
    let mut state = images();
    let first = frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(asked(&first, &ImageAction::RetryCopies));
    let next = frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(!asked(&next, &ImageAction::RetryCopies));
    state.select_tool(Tool::Chat);
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    state.select_tool(Tool::Images);
    let back = frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(asked(&back, &ImageAction::RetryCopies));
}

#[test]
fn image_view_status_never_overlaps_the_folder_button() {
    let narrowest = Some(crate::theme::SIDE_MIN);
    for (width, side, shown) in [
        (1200.0, None, true),
        (1200.0, narrowest, true),
        (1200.0, None, false),
        (700.0, narrowest, true),
    ] {
        let ctx = egui::Context::default();
        let mut state = images();
        state.image.status.state = slimllm_image::ops_types::State::Releasing;
        state.show_side = shown;
        state.pane_widths.images_side = side;
        for _ in 0..8 {
            frame(&ctx, &mut state, sized(width, 800.0));
        }
        let rect = |id| ctx.read_response(id).expect("widget is drawn").rect;
        let toggle = crate::view_widgets::side_toggle_id();
        let (status, toggle, tools) = (rect(status_id()), rect(toggle), rect(tools_id()));
        let case = format!("{width} {side:?} {shown}: {status:?} {toggle:?}");
        assert!(status.max.x <= toggle.min.x - 11.5, "{case}");
        assert!(status.min.x >= tools.max.x, "{case}");
        // With room for it, the status ends where the center pane does.
        if width > 1000.0 && shown && side.is_none() {
            let pane = width - crate::theme::RIGHT_WIDTH;
            assert!((status.max.x - pane).abs() < 2.0, "{case}");
        }
    }
}

#[test]
fn image_view_copy_warning_shows_until_the_window_has_copied_everything() {
    let ctx = egui::Context::default();
    let mut state = images();
    settle(&ctx, &mut state);
    assert!(ctx.read_response(warning_id()).is_none());
    let mut status = state.image.status.clone();
    status.output_warning = Some("Could not copy to X. It will be copied later.".into());
    state.image.apply_status(status.clone());
    settle(&ctx, &mut state);
    assert!(ctx.read_response(warning_id()).is_some());
    state.on_image_reply(crate::image_backend::ImageReply::Copied {
        folder: "pictures".into(),
        done: Default::default(),
        quiet: true,
    });
    assert!(state.image.notice.is_none());
    // The unchanged status does not bring it back.
    state.image.apply_status(status);
    assert!(state.image.output_warning().is_none());
}
