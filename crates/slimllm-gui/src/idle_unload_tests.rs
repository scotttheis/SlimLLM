use std::time::{Duration, Instant};

use eframe::egui;

use super::{IdleUnload, Tab, box_id, keep_loaded_row};
use crate::image_state::ImageAction;
use crate::state::{Action, GuiState};
use crate::view::tests::sized;

const MIN: Duration = Duration::from_secs(60);

fn picture_model_loaded() -> GuiState {
    let mut state = crate::view::tests::state();
    state.image.enabled = true;
    state.image.status.loaded = true;
    state.image.status.holds_gpu = true;
    state
}

fn unloads_images(actions: &[Action]) -> bool {
    actions
        .iter()
        .any(|a| matches!(a, Action::Image(ImageAction::Unload)))
}

#[test]
fn zero_never_unloads() {
    let mut state = picture_model_loaded();
    let start = Instant::now();
    let (actions, again) = state.idle_step(start);
    assert!(actions.is_empty() && again.is_none());
    let (actions, _) = state.idle_step(start + 1000 * MIN);
    assert!(actions.is_empty());
}

#[test]
fn an_idle_model_is_unloaded_after_its_minutes_and_use_starts_the_wait_again() {
    let mut state = picture_model_loaded();
    state.idle.set(Tab::Images, 10);
    let start = Instant::now();
    assert!(state.idle_step(start).0.is_empty());
    assert!(state.idle_step(start + 9 * MIN).0.is_empty());

    // A picture being made at minute 9 counts as use.
    state.image.status.state = slimllm_image::ops_types::State::Working;
    assert!(state.idle_step(start + 9 * MIN).0.is_empty());
    state.image.status.state = slimllm_image::ops_types::State::Idle;
    assert!(state.idle_step(start + 18 * MIN).0.is_empty());
    assert!(unloads_images(&state.idle_step(start + 19 * MIN).0));
}

#[test]
fn a_model_that_is_not_loaded_is_left_alone() {
    let mut state = picture_model_loaded();
    state.image.status.loaded = false;
    state.image.status.holds_gpu = false;
    state.idle.set(Tab::Images, 1);
    let start = Instant::now();
    state.idle_step(start);
    let (actions, again) = state.idle_step(start + 100 * MIN);
    assert!(actions.is_empty() && again.is_none());
}

#[test]
fn another_program_using_the_chat_model_shows_in_its_request_numbers() {
    let mut idle = IdleUnload::default();
    idle.on_chat_requests(false, "1,2".into());
    assert!(!idle.chat_used_elsewhere);
    idle.on_chat_requests(false, "1,2".into());
    assert!(!idle.chat_used_elsewhere);
    idle.on_chat_requests(false, "1,3".into());
    assert!(idle.chat_used_elsewhere);
    idle.chat_used_elsewhere = false;
    idle.on_chat_requests(true, "1,3".into());
    assert!(idle.chat_used_elsewhere);
}

#[test]
fn the_box_takes_a_typed_number_when_it_is_left() {
    let ctx = egui::Context::default();
    let mut state = picture_model_loaded();
    let frame = |state: &mut GuiState, events: Vec<egui::Event>| {
        let mut input = sized(400.0, 200.0);
        input.events = events;
        ctx.run_ui(input, |ui| keep_loaded_row(ui, state, Tab::Images))
            .drop_without_applying_deltas();
    };
    frame(&mut state, Vec::new());
    ctx.memory_mut(|m| m.request_focus(box_id(Tab::Images)));
    frame(&mut state, Vec::new());
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    frame(
        &mut state,
        vec![key(egui::Key::A, egui::Modifiers::COMMAND)],
    );
    frame(&mut state, vec![egui::Event::Text("15".into())]);
    assert_eq!(state.idle.keep.images, 0, "not taken while being typed");
    frame(
        &mut state,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    frame(&mut state, Vec::new());
    assert_eq!(state.idle.keep.images, 15);
}
