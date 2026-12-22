use std::path::PathBuf;

use slimllm_audio::narrators::{AccentTag, GenderTag, NarratorStore};

use super::{AudioNarratorState, NarratorAction};
use crate::audio_gen::AudioGenState;
use crate::audio_state::AudioState;
use crate::state::Action;

fn sample_state() -> AudioNarratorState {
    let directory = tempfile::tempdir().unwrap();
    let mut store = NarratorStore::load(directory.path()).unwrap();
    store
        .add_from_preset("US woman", "kokoro", "af_heart")
        .unwrap();
    store
        .add_from_preset("UK man", "kokoro", "bm_george")
        .unwrap();
    store
        .add_from_preset("Other", "vibevoice", "reader")
        .unwrap();
    store
        .set_tags("US woman", AccentTag::Us, GenderTag::Female)
        .unwrap();
    store
        .set_tags("UK man", AccentTag::Uk, GenderTag::Male)
        .unwrap();
    store
        .set_tags("Other", AccentTag::Other, GenderTag::Other)
        .unwrap();
    AudioNarratorState {
        narrators: store.narrators().to_vec(),
        loaded_engine: Some("kokoro".into()),
        presets: vec!["af_heart".into(), "af_sky".into()],
        ..Default::default()
    }
}

#[test]
fn accent_and_gender_filters_narrow_the_narrator_list() {
    let mut state = sample_state();

    state.accent_filter = Some(AccentTag::Uk);
    assert_eq!(
        state
            .visible()
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["UK man"]
    );
    state.accent_filter = None;
    state.gender_filter = Some(GenderTag::Female);
    assert_eq!(
        state
            .visible()
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["US woman"]
    );
}

#[test]
fn narrator_needs_engine_label_and_selectability_follow_the_loaded_engine() {
    let state = sample_state();

    assert_eq!(
        state.narrators[2].needs_engine(state.loaded_engine.as_deref()),
        Some("needs vibevoice".into())
    );
    assert!(!state.is_selectable("Other"));
    assert!(state.is_selectable("US woman"));
}

#[test]
fn headless_clip_and_prompt_requests_use_the_selected_path() {
    let mut state = sample_state();
    state.new_name = "New voice".into();
    let clip = PathBuf::from("reference.wav");

    assert_eq!(
        state.request_add_clip(clip.clone()),
        Some(NarratorAction::AddClip {
            name: "New voice".into(),
            engine: "kokoro".into(),
            path: clip,
        })
    );
    assert!(matches!(
        state.request_add_prompt(PathBuf::from("converted.safetensors")),
        Some(NarratorAction::AddPrompt { .. })
    ));
}

#[test]
fn delete_and_voice_edits_are_refused_while_generation_is_paused() {
    let mut audio = AudioState {
        generating: true,
        generation: AudioGenState {
            phase: slimllm_audio::worker::GenState::Paused,
            ..Default::default()
        },
        narrators: sample_state(),
        ..Default::default()
    };
    audio.narrators.select(Some("US woman"));

    assert!(
        audio
            .request_narrator_action(NarratorAction::Delete {
                name: "US woman".into()
            })
            .is_none()
    );
    assert_eq!(
        audio.narrators.message.as_deref(),
        Some("Stop generation first")
    );
    audio.narrators.message = None;
    if let Some(draft) = audio.narrators.draft.as_mut() {
        draft.speed = 1.5;
    }
    let update = audio.narrators.request_update().unwrap();

    assert!(audio.request_narrator_action(update).is_none());
    assert_eq!(
        audio.narrators.message.as_deref(),
        Some("Stop generation first")
    );
}

#[test]
fn color_and_tag_edits_do_not_trigger_the_voice_generation_guard() {
    let mut audio = AudioState {
        generating: true,
        narrators: sample_state(),
        ..Default::default()
    };
    audio.narrators.select(Some("US woman"));
    if let Some(draft) = audio.narrators.draft.as_mut() {
        draft.color = [1, 2, 3, 255];
        draft.accent = AccentTag::Other;
    }
    let update = audio.narrators.request_update().unwrap();

    assert!(matches!(
        audio.request_narrator_action(update),
        Some(Action::Audio(_))
    ));
}

#[test]
fn only_narrators_the_loaded_model_can_speak_are_usable_and_search_and_sort_apply() {
    let mut state = sample_state();
    let names = |state: &AudioNarratorState| {
        state
            .visible()
            .iter()
            .map(|item| item.name.clone())
            .collect::<Vec<_>>()
    };

    assert_eq!(names(&state), ["UK man", "US woman"]);
    state.search = "us".into();
    assert_eq!(names(&state), ["US woman"]);
    state.search.clear();
    state.sort = super::NarratorSort::Gender;
    assert_eq!(names(&state), ["UK man", "US woman"]);
    state.sort = super::NarratorSort::Accent;
    assert_eq!(names(&state), ["US woman", "UK man"]);
    state.loaded_engine = None;
    assert!(state.usable().is_empty());
}

#[test]
fn only_the_chosen_models_narrators_show() {
    let mut state = sample_state();
    let names = |state: &AudioNarratorState| {
        state
            .visible()
            .iter()
            .map(|item| item.name.clone())
            .collect::<Vec<_>>()
    };
    state.shown_engine = Some("vibevoice".into());
    assert_eq!(names(&state), ["Other"]);
    state.shown_engine = Some("kokoro".into());
    assert_eq!(names(&state), ["UK man", "US woman"]);
    state.shown_engine = Some("qwen".into());
    assert!(state.usable().is_empty());
}
