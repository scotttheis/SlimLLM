use eframe::egui;
use slimllm_audio::worker::GenState;
use slimllm_core::audio_config::ExportFormat;

use super::*;
use crate::audio_gen::ExportState;
use crate::audio_state::AudioAction;
use crate::state::{Action, GuiState, Tool};
use crate::view::tests::{frame, pointer, sized};

fn state() -> GuiState {
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.select_tool(Tool::Audio);
    state.audio.loaded_model = Some("fake".into());
    crate::audio_book_sample::install(&mut state);
    state
}

fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) -> Vec<Action> {
    for _ in 0..2 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(id)
        .expect("control is drawn")
        .rect
        .center();
    frame(ctx, state, pointer(at, None));
    frame(ctx, state, pointer(at, Some(true)));
    let actions = frame(ctx, state, pointer(at, Some(false)));
    frame(ctx, state, pointer(at, None));
    actions
}

#[test]
fn left_bar_renders_progress_and_transport_controls() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.audio.generating = true;
    state.audio.generation.phase = GenState::Processing;
    state.audio.generation.progress_done = 3;
    state.audio.generation.progress_total = 12;
    state.audio.generation.transport_status = "Playing line 12".into();
    frame(&ctx, &mut state, sized(1200.0, 800.0));

    for id in [
        generate_button_id("Generate All"),
        generate_button_id("Generate Selected"),
        generate_button_id("Pause"),
        generate_button_id("Continue"),
        generate_button_id("Regenerate All"),
        transport_button_id("Play"),
        transport_button_id("Pause/Resume"),
        transport_button_id("Stop"),
        progress_id(),
        transport_status_id(),
    ] {
        assert!(ctx.read_response(id).is_some(), "control {id:?}");
    }
    assert_eq!(state.audio.generation.progress_text(), "Processing 3/12");
}

#[test]
fn generate_selected_and_transport_buttons_return_the_expected_actions() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.audio.book.selection.clear();
    assert!(click(&ctx, &mut state, generate_button_id("Generate Selected"),).is_empty());

    state.audio.book.selection.insert("2".into());
    let actions = click(&ctx, &mut state, generate_button_id("Generate Selected"));
    assert!(matches!(
        actions.as_slice(),
        [Action::Audio(AudioAction::Gen(crate::audio_gen::AudioGenAction::Start(
            slimllm_audio::worker::Job::GenerateSelected(ids)
        )))] if ids.len() == 1 && ids[0] == "2"
    ));

    state.audio.generating = false;
    state.audio.generation.phase = GenState::Idle;
    let play = click(&ctx, &mut state, transport_button_id("Play"));
    assert!(matches!(
        play.as_slice(),
        [Action::Audio(AudioAction::Gen(
            crate::audio_gen::AudioGenAction::Play
        ))]
    ));
}

#[test]
fn left_bar_export_renders_format_sliders_progress_and_live_stream() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.audio.generation.export_format = ExportFormat::M4b;
    state.audio.generation.export_state = ExportState::Exporting;
    state.audio.generation.export_percent = 40;
    state.audio.generation.live_streaming = true;
    frame(&ctx, &mut state, sized(1200.0, 800.0));

    for id in [
        export_format_id(),
        export_button_id(),
        line_gap_id(),
        sentence_gap_id(),
        live_stream_id(),
    ] {
        assert!(ctx.read_response(id).is_some(), "control {id:?}");
    }
    assert_eq!(state.audio.generation.export_label(), "Exporting 40%");
    assert_eq!(state.audio.generation.export_format, ExportFormat::M4b);
    assert!(state.audio.generation.live_streaming);
}

#[test]
fn export_button_requests_a_save_location_before_exporting() {
    let ctx = egui::Context::default();
    let mut state = state();
    let actions = click(&ctx, &mut state, export_button_id());
    assert!(matches!(
        actions.as_slice(),
        [Action::Audio(AudioAction::Gen(
            crate::audio_gen::AudioGenAction::ChooseExport
        ))]
    ));
    assert_eq!(state.audio.generation.export_state, ExportState::Choosing);
}

#[test]
fn regenerate_all_uses_a_confirmation_modal_and_cancel_clears_it() {
    let ctx = egui::Context::default();
    let mut state = state();
    click(&ctx, &mut state, generate_button_id("Regenerate All"));
    assert!(state.audio.generation.regenerate_confirmation);

    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(ctx.read_response(regenerate_modal_id()).is_some());
    let actions = click(&ctx, &mut state, regenerate_cancel_id());
    assert!(
        actions.is_empty(),
        "Cancel should not produce actions: {actions:?}"
    );
    assert!(
        !state.audio.generation.regenerate_confirmation,
        "confirmation remained set after the Cancel click"
    );
    assert!(!state.audio.generating);
}
