use slimllm_audio::download::Progress;
use slimllm_audio::install::{Availability, CatalogEntry};
use slimllm_audio::traits::ModelEntry;
use slimllm_core::models::{Availability as HubAvailability, Entry, FileSpec, Kind};

use super::*;
use crate::audio_state::AudioAction;

fn entry(id: &str, availability: Availability) -> CatalogEntry {
    CatalogEntry {
        id: id.into(),
        name: id.to_uppercase(),
        description: "test model".into(),
        speed_note: String::new(),
        licence: "Apache-2.0".into(),
        size_bytes: 300 * 1024 * 1024,
        default: id == "kokoro",
        gated: availability == Availability::NeedsSignIn,
        own: false,
        availability,
    }
}

fn state() -> GuiState {
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.audio.picker.catalog = vec![
        entry("kokoro", Availability::Download),
        entry("gated", Availability::NeedsSignIn),
        entry("ready", Availability::Installed),
    ];
    state
}

fn hub_entry(id: &str, availability: HubAvailability) -> Entry {
    Entry {
        id: id.into(),
        kind: Kind::Audio,
        name: id.into(),
        about: String::new(),
        files: Vec::<FileSpec>::new(),
        licence: String::new(),
        gated: false,
        min_vram_mib: None,
        suggested: true,
        place: None,
        engine_id: None,
        page: None,
        local_bytes: None,
        availability,
    }
}

#[test]
fn a_click_starts_one_download_at_a_time() {
    let mut state = state();
    let action = state.request_model_download("kokoro");
    assert!(matches!(
        action,
        Some(Action::Audio(AudioAction::Picker(PickerAction::Download(ref id)))) if id == "kokoro"
    ));
    assert!(state.audio.picker.downloading());
    assert!(state.request_model_download("kokoro").is_none());
    assert!(
        state
            .audio
            .picker
            .message
            .as_deref()
            .unwrap()
            .contains("Wait")
    );
    assert!(state.request_cancel_download().is_some());
}

#[test]
fn a_gated_model_opens_the_sign_in_step_and_downloads_nothing() {
    let mut state = state();
    assert!(state.request_model_download("gated").is_none());
    assert_eq!(state.audio.picker.sign_in_for.as_deref(), Some("gated"));
    assert!(!state.audio.picker.downloading());
    assert!(
        state.request_model_download("ready").is_none(),
        "installed: nothing to do"
    );
}

#[test]
fn the_token_field_is_cleared_when_saved() {
    let mut state = state();
    assert!(state.request_save_token().is_none(), "empty field");
    state.audio.picker.token_input = "  hf_secret_value  ".into();
    let action = state.request_save_token();
    assert!(matches!(
        action,
        Some(Action::Audio(AudioAction::Picker(PickerAction::SaveToken(ref t)))) if t == "hf_secret_value"
    ));
    assert!(state.audio.picker.token_input.is_empty());
}

#[test]
fn a_finished_download_refreshes_the_lists_and_selects_a_model() {
    let mut state = state();
    state.request_model_download("kokoro");
    state.apply_picker_reply(PickerReply::Progress(Progress {
        bytes_done: 50,
        bytes_total: 100,
        ..Progress::default()
    }));
    assert_eq!(
        state.audio.picker.download.as_ref().unwrap().1.bytes_done,
        50
    );
    state.apply_picker_reply(PickerReply::Done {
        message: Some("kokoro is installed.".into()),
        needs_sign_in: None,
        catalog: vec![entry("kokoro", Availability::Installed)],
        installed: vec![ModelEntry {
            id: "kokoro".into(),
            engine: "kokoro".into(),
            dir: Default::default(),
            approx_vram_mb: 2000,
        }],
        has_token: false,
    });
    assert!(!state.audio.picker.downloading());
    assert_eq!(state.audio.models.len(), 1);
    assert_eq!(state.audio.selected_model.as_deref(), Some("kokoro"));
}

#[test]
fn the_side_panel_draws_a_download_button_for_missing_models() {
    let ctx = eframe::egui::Context::default();
    let mut state = state();
    for _ in 0..2 {
        let mut actions = Vec::new();
        ctx.run_ui(crate::view::tests::sized(1200.0, 900.0), |ui| {
            crate::audio_side::side_panel(ui, &mut state, &mut actions);
        })
        .drop_without_applying_deltas();
    }
    assert!(
        ctx.read_response(crate::audio_picker_view::download_id("kokoro"))
            .is_some()
    );
    assert!(
        ctx.read_response(crate::audio_picker_view::add_own_id())
            .is_some()
    );
}

#[test]
fn the_shared_hub_picker_keeps_only_the_add_own_control() {
    let ctx = eframe::egui::Context::default();
    let mut state = state();
    state.hub.available = true;
    for _ in 0..2 {
        let mut actions = Vec::new();
        ctx.run_ui(crate::view::tests::sized(1200.0, 900.0), |ui| {
            crate::audio_side::side_panel(ui, &mut state, &mut actions);
        })
        .drop_without_applying_deltas();
    }
    assert!(
        ctx.read_response(crate::audio_picker_view::download_id("kokoro"))
            .is_none()
    );
    assert!(
        ctx.read_response(crate::audio_picker_view::add_own_id())
            .is_some()
    );
}

#[test]
fn a_hub_get_refreshes_audio_models_before_using_the_normal_load_path() {
    let mut state = state();
    state.hub.available = true;
    state.audio.selected_model = Some("hub-audio".into());
    state.hub.entries = vec![hub_entry(
        "hub-audio",
        HubAvailability::Download { bytes_left: 100 },
    )];

    assert!(matches!(
        state.request_audio_load(),
        Some(Action::Hub(crate::hub_state::HubAction::Get(id))) if id == "hub-audio"
    ));
    assert!(
        state.advance_audio_get().is_none(),
        "wait for download progress"
    );
    state.hub.downloading.insert("hub-audio".into(), (0, 100));
    assert!(
        state.advance_audio_get().is_none(),
        "download is still active"
    );
    state.hub.downloading.remove("hub-audio");
    assert!(matches!(
        state.advance_audio_get(),
        Some(Action::Audio(AudioAction::Picker(PickerAction::Refresh)))
    ));

    state.apply_picker_reply(PickerReply::Done {
        message: None,
        needs_sign_in: None,
        catalog: vec![entry("hub-audio", Availability::Installed)],
        installed: vec![ModelEntry {
            id: "hub-audio".into(),
            engine: "hub-audio".into(),
            dir: Default::default(),
            approx_vram_mb: 2048,
        }],
        has_token: false,
    });

    assert!(matches!(
        state.advance_audio_get(),
        Some(Action::Audio(AudioAction::Load { model, .. })) if model.id == "hub-audio"
    ));
    assert!(state.audio.picker.get_after_load.is_none());
}

#[test]
fn stopping_an_audio_get_cancels_it_and_discards_the_pending_load() {
    let mut state = state();
    state.hub.available = true;
    state.audio.selected_model = Some("hub-audio".into());
    state.audio.picker.get_after_load = Some("hub-audio".into());
    state.audio.picker.get_progress_seen = true;
    state.hub.downloading.insert("hub-audio".into(), (5, 10));

    assert!(matches!(
        state.request_stop_audio_get(),
        Some(Action::Hub(crate::hub_state::HubAction::Cancel(id))) if id == "hub-audio"
    ));
    assert!(state.audio.picker.get_after_load.is_none());
}

#[test]
fn every_row_shows_its_licence_before_the_download_button() {
    let dir = tempfile::tempdir().unwrap();
    let rows = slimllm_audio::install::catalog(dir.path(), dir.path());
    let indextts = rows.iter().find(|row| row.id == "indextts2").unwrap();
    let line = crate::audio_picker_view::licence_line(indextts).unwrap();
    assert!(line.starts_with("Licence: "));
    assert!(line.contains("Bilibili") && line.contains("CC-BY-NC-4.0"));
    let mut own = entry("mine", Availability::Installed);
    own.own = true;
    own.licence = "your own".into();
    assert!(crate::audio_picker_view::licence_line(&own).is_none());
    own.own = false;
    own.licence = " ".into();
    assert!(crate::audio_picker_view::licence_line(&own).is_none());
}
