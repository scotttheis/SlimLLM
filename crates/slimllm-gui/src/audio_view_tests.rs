use crate::gpu_handback::{release_error_id, release_id};
use eframe::egui;
use slimllm_core::engine::lease::Lease;

use super::{menu_item_id, modal_heading_id, reload_id, tab_id};
use crate::audio_state::{AudioRibbonTab, ConfirmUnload};
use crate::ribbon::RibbonTab;
use crate::state::{Role, Tool};
use crate::tool_switch::tool_id;
use crate::view::tests::{frame, pointer, sized, state};
use crate::view_ribbon::tab_id as chat_tab_id;

fn click(ctx: &egui::Context, state: &mut crate::state::GuiState, id: egui::Id) {
    for _ in 0..8 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(id)
        .expect("button is drawn")
        .rect
        .center();
    frame(ctx, state, pointer(at, None));
    frame(ctx, state, pointer(at, Some(true)));
    frame(ctx, state, pointer(at, Some(false)));
    frame(ctx, state, pointer(at, None));
}

#[test]
fn the_tool_switch_is_left_of_tabs_and_preserves_chat_state() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.audio.enabled = true;
    state.push(Role::User, "keep this line");
    state.input = "keep this input".into();
    state.streaming = Some(9);
    state.audio.selected_model = Some("voice-model".into());
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    let audio = ctx
        .read_response(tool_id(Tool::Audio))
        .expect("Audio selector");
    let chat_tab = ctx
        .read_response(chat_tab_id(RibbonTab::View))
        .expect("Chat ribbon tab");
    assert!(audio.rect.left() < chat_tab.rect.left());

    click(&ctx, &mut state, tool_id(Tool::Audio));
    assert_eq!(state.tool, Tool::Audio);
    assert_eq!(
        state.lines.last().map(|line| line.text.as_str()),
        Some("keep this line")
    );
    assert_eq!(state.input, "keep this input");
    assert_eq!(state.streaming, Some(9));
    assert_eq!(state.audio.selected_model.as_deref(), Some("voice-model"));
    assert!(
        ctx.read_response(crate::audio_book_view::open_id())
            .is_some()
    );

    click(&ctx, &mut state, tool_id(Tool::Chat));
    assert_eq!(state.tool, Tool::Chat);
    assert!(ctx.read_response(chat_tab_id(RibbonTab::View)).is_some());
}

#[test]
fn audio_menus_are_dropdowns_and_narrators_sit_in_the_right_bar() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.audio.enabled = true;
    state.select_tool(Tool::Audio);
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    for tab in AudioRibbonTab::ALL {
        assert!(
            ctx.read_response(tab_id(tab)).is_some(),
            "{} is drawn",
            tab.label()
        );
    }
    assert!(ctx.read_response(chat_tab_id(RibbonTab::View)).is_none());

    assert!(
        ctx.read_response(crate::audio_book_view::open_id())
            .is_some(),
        "Open is in the left bar, not a tab"
    );
    assert!(
        ctx.read_response(crate::audio_narr_view_ids::manage_button_id())
            .is_none(),
        "no narrator can be spoken, so the right bar shows no Narrators card"
    );
    assert!(
        ctx.read_response(crate::audio_saved_view::save_book_id())
            .is_none(),
        "menu closed"
    );
    click(&ctx, &mut state, tab_id(AudioRibbonTab::Tools));
    assert!(
        ctx.read_response(crate::audio_saved_view::save_book_id())
            .is_some(),
        "Tools drops down"
    );
    assert!(
        ctx.read_response(crate::audio_narr_view_ids::manage_menu_id())
            .is_some(),
        "Tools has Manage Narrators"
    );
}

#[test]
fn a_disabled_audio_config_hides_the_audio_tab() {
    let ctx = egui::Context::default();
    let mut state = state();
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(tool_id(Tool::Chat)).is_some());
    assert!(ctx.read_response(tool_id(Tool::Audio)).is_none());
}

#[test]
fn shared_view_help_and_confirmation_modal_draw() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.audio.enabled = true;
    state.select_tool(Tool::Audio);
    click(&ctx, &mut state, tab_id(AudioRibbonTab::View));
    click(&ctx, &mut state, menu_item_id("Hide right bar"));
    assert!(!state.show_side);
    click(&ctx, &mut state, tab_id(AudioRibbonTab::Help));
    click(&ctx, &mut state, menu_item_id("Quick start"));
    assert!(state.audio.help_open);
    assert!(
        ctx.read_response(crate::audio_help::help_item_id("Ctrl+S"))
            .is_some()
    );
    frame(&ctx, &mut state, crate::view::tests::key(egui::Key::Escape));
    assert!(!state.audio.help_open);

    state.audio.confirm_modal = Some(ConfirmUnload {
        audio_model: "voice-model".into(),
        chat_model: "chat-model".into(),
        dont_ask_again: false,
    });
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(modal_heading_id()).is_some());
}

#[test]
fn chat_lease_banner_has_release_and_previous_models_have_reload_buttons() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.audio.enabled = true;
    state.audio.lease = Some(Lease::for_this_process("voice-model"));
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(release_id()).is_some());

    state.audio.error =
        Some("Audio is still running in another process. Unload it in its window first.".into());
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(release_error_id()).is_some());

    state.audio.lease = None;
    state.audio.previous_models = vec!["chat-model".into()];
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(reload_id("chat-model")).is_some());
}
