use eframe::egui;
use slimllm_audio::narrators::{AccentTag, GenderTag, NarratorStore};

use super::{manage_window, narrators_section};
use crate::audio_narr_view_ids::{
    add_clip_id, add_preset_id, add_prompt_id, apply_id, delete_id, filter_button_id,
    manage_button_id, manage_narrator_entry_id, narrator_entry_id, new_name_id,
};
use crate::state::{Action, GuiState};

fn state() -> GuiState {
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    store
        .add_from_preset("US Reader", "kokoro", "af_heart")
        .unwrap();
    store
        .add_from_preset("UK Reader", "kokoro", "bf_emma")
        .unwrap();
    store
        .add_from_preset("Vibe Reader", "vibevoice", "reader")
        .unwrap();
    store
        .set_tags("US Reader", AccentTag::Us, GenderTag::Female)
        .unwrap();
    store
        .set_tags("UK Reader", AccentTag::Uk, GenderTag::Male)
        .unwrap();
    store
        .set_tags("Vibe Reader", AccentTag::Other, GenderTag::Other)
        .unwrap();
    state.audio.narrators.narrators = store.narrators().to_vec();
    state.audio.narrators.set_engine(
        Some("kokoro".into()),
        vec!["af_heart".into(), "bf_emma".into()],
    );
    state
}

#[test]
fn narrators_section_renders_filters_and_applies_them_to_its_list() {
    let context = egui::Context::default();
    let mut state = state();
    state.audio.narrators.accent_filter = Some(AccentTag::Us);
    context
        .run_ui(egui::RawInput::default(), |ui| {
            narrators_section(ui, &mut state);
        })
        .drop_without_applying_deltas();

    assert!(context.read_response(filter_button_id()).is_some());
    assert!(context.read_response(manage_button_id()).is_some());
    assert!(
        context
            .read_response(narrator_entry_id("US Reader"))
            .is_some()
    );
    assert!(
        context
            .read_response(narrator_entry_id("UK Reader"))
            .is_none()
    );
}

#[test]
fn narrators_for_another_model_are_not_listed_and_an_empty_card_hides() {
    let context = egui::Context::default();
    let mut state = state();
    context
        .run_ui(egui::RawInput::default(), |ui| {
            narrators_section(ui, &mut state);
        })
        .drop_without_applying_deltas();

    assert!(
        context
            .read_response(narrator_entry_id("Vibe Reader"))
            .is_none()
    );
    assert!(super::has_narrator_options(&state));
    state
        .audio
        .narrators
        .set_engine(Some("pocket".into()), vec![]);
    assert!(!super::has_narrator_options(&state));
}

#[test]
fn manage_narrators_window_renders_add_edit_colour_tags_and_delete_controls() {
    let context = egui::Context::default();
    let mut state = state();
    state.audio.narrators.manager_open = true;
    state.audio.narrators.new_name = "New reader".into();
    state.audio.narrators.select(Some("US Reader"));
    let mut actions = Vec::<Action>::new();
    context
        .run_ui(egui::RawInput::default(), |ui| {
            narrators_section(ui, &mut state);
            manage_window(ui.ctx(), &mut state, &mut actions);
        })
        .drop_without_applying_deltas();

    for id in [
        new_name_id(),
        add_preset_id(),
        add_clip_id(),
        add_prompt_id(),
        apply_id(),
        delete_id(),
    ] {
        assert!(context.read_response(id).is_some(), "control {id:?}");
    }
    assert!(context.read_response(filter_button_id()).is_some());
    let listed = context
        .read_response(narrator_entry_id("US Reader"))
        .expect("narrator remains visible");
    let manager_entry = context
        .read_response(manage_narrator_entry_id("US Reader"))
        .expect("manager narrator entry");
    assert!(manager_entry.rect.left() > listed.rect.right());
    assert!(actions.is_empty());
}
