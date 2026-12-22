use eframe::egui;
use slimllm_audio::traits::ModelEntry;
use slimllm_core::models::{Availability, Entry, FileSpec, Kind};

use super::{StateTone, load_id, model_id, picker_id, side_panel, state_word, unload_id};
use crate::audio_state::ModelOp;
use crate::view::tests::{pointer, sized};

fn frame(ctx: &egui::Context, state: &mut crate::state::GuiState) {
    let mut actions = Vec::new();
    ctx.run_ui(sized(1200.0, 800.0), |ui| {
        side_panel(ui, state, &mut actions);
    })
    .drop_without_applying_deltas();
}

fn click(ctx: &egui::Context, state: &mut crate::state::GuiState, at: egui::Pos2) {
    for pressed in [None, Some(true), Some(false), None] {
        ctx.run_ui(pointer(at, pressed), |ui| {
            let mut actions = Vec::new();
            side_panel(ui, state, &mut actions);
        })
        .drop_without_applying_deltas();
    }
}

fn click_actions(
    ctx: &egui::Context,
    state: &mut crate::state::GuiState,
    at: egui::Pos2,
) -> Vec<crate::state::Action> {
    let mut actions = Vec::new();
    for pressed in [None, Some(true), Some(false), None] {
        let mut frame_actions = Vec::new();
        ctx.run_ui(pointer(at, pressed), |ui| {
            side_panel(ui, state, &mut frame_actions);
        })
        .drop_without_applying_deltas();
        actions.extend(frame_actions);
    }
    actions
}

fn entry(id: &str, mb: u32) -> ModelEntry {
    ModelEntry {
        id: id.into(),
        engine: "fake".into(),
        dir: Default::default(),
        approx_vram_mb: mb,
    }
}

fn hub_entry(id: &str, name: &str, suggested: bool) -> Entry {
    Entry {
        id: id.into(),
        kind: Kind::Audio,
        name: name.into(),
        about: String::new(),
        files: vec![FileSpec {
            path: format!("{id}.safetensors"),
            bytes: 2_000_000_000,
            sha256: String::new(),
            url: String::new(),
        }],
        licence: String::new(),
        gated: false,
        min_vram_mib: None,
        suggested,
        place: None,
        engine_id: None,
        page: None,
        local_bytes: None,
        availability: Availability::Download {
            bytes_left: 2_000_000_000,
        },
    }
}

fn visible_texts(ctx: &egui::Context, state: &mut crate::state::GuiState) -> Vec<String> {
    fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, out)),
            _ => {}
        }
    }

    let mut texts = Vec::new();
    let output = ctx.run_ui(sized(1200.0, 800.0), |ui| {
        let mut actions = Vec::new();
        side_panel(ui, state, &mut actions);
    });
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut texts);
    }
    output.drop_without_applying_deltas();
    texts
}

#[test]
fn the_model_dropdown_load_unload_and_vram_are_present() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.audio.models = vec![entry("voice-a", 2048), entry("voice-b", 3072)];
    state.audio.selected_model = Some("voice-a".into());

    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    assert!(ctx.read_response(load_id()).is_some());
    assert!(ctx.read_response(unload_id()).is_some());
    let combo = ctx.read_response(picker_id()).expect("dropdown drawn").rect;

    // Open the dropdown, then pick the second model from its list.
    click(&ctx, &mut state, combo.center());
    let voice_b = ctx
        .read_response(model_id("voice-b"))
        .expect("second model listed in the open dropdown")
        .rect;
    click(&ctx, &mut state, voice_b.center());
    assert_eq!(state.audio.selected_model.as_deref(), Some("voice-b"));
}

#[test]
fn audio_picker_sections_show_ready_suggested_and_collapsed_more() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.audio.models = vec![entry("ready-audio", 2048)];
    state.audio.selected_model = Some("ready-audio".into());
    state.hub.available = true;
    state.hub.entries = vec![
        hub_entry("suggested-audio", "Suggested audio", true),
        hub_entry("more-audio", "More audio", false),
    ];

    frame(&ctx, &mut state);
    let combo = ctx.read_response(picker_id()).expect("dropdown drawn").rect;
    click(&ctx, &mut state, combo.center());

    let shown = visible_texts(&ctx, &mut state);
    let ready = shown
        .iter()
        .position(|text| text == "READY")
        .expect("Ready section");
    let installed = shown
        .iter()
        .position(|text| text.starts_with("ready-audio\nSize unknown · up to about 2.0 GB"))
        .expect("installed model row");
    let suggested = shown
        .iter()
        .position(|text| text == "SUGGESTED FOR YOUR GRAPHICS CARD")
        .expect("Suggested section");
    let more = shown
        .iter()
        .position(|text| text.starts_with("More models"))
        .expect("More models control");
    assert!(ready < installed && installed < suggested && suggested < more);
    assert!(!shown.iter().any(|text| text.contains("More audio")));
}

#[test]
fn audio_picker_explains_eight_twenty_four_and_unknown_memory() {
    for (vram, card_line, badge) in [
        (
            Some(8 * 1024),
            "Your graphics card: 8 GB — suggested models fit it.",
            Some("Needs about 12 GB"),
        ),
        (
            Some(24 * 1024),
            "Your graphics card: 24 GB — suggested models fit it.",
            Some("Fits your card"),
        ),
        (
            None,
            "Couldn't read your graphics card's memory — showing the smallest models.",
            None,
        ),
    ] {
        let ctx = egui::Context::default();
        let mut state = crate::view::tests::state();
        state.audio.enabled = true;
        state.audio.models = vec![entry("ready-audio", 2048)];
        state.audio.selected_model = Some("ready-audio".into());
        state.hub.available = true;
        state.hub.gpu_vram_mib = vram;
        let mut model = hub_entry("audio-model", "Audio model", true);
        model.min_vram_mib = Some(12 * 1024);
        state.hub.entries = vec![model];

        frame(&ctx, &mut state);
        let combo = ctx.read_response(picker_id()).expect("dropdown drawn").rect;
        click(&ctx, &mut state, combo.center());
        let shown = visible_texts(&ctx, &mut state);
        assert!(shown.iter().any(|text| text == card_line), "{shown:?}");
        let row = shown
            .iter()
            .find(|text| text.starts_with("Audio model\n"))
            .expect("the model row is shown");
        assert!(row.contains("2.0 GB"), "{row}");
        if let Some(badge) = badge {
            assert!(row.contains(badge), "{row}");
        } else {
            assert!(!row.contains("Fits your card"), "{row}");
            assert!(!row.contains("Needs about"), "{row}");
        }
    }
}

#[test]
fn audio_picker_selects_a_hub_model_without_downloading_it() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.audio.models = vec![entry("ready-audio", 2048)];
    state.audio.selected_model = Some("ready-audio".into());
    state.hub.available = true;
    state.hub.entries = vec![hub_entry("suggested-audio", "Suggested audio", true)];

    frame(&ctx, &mut state);
    let combo = ctx.read_response(picker_id()).expect("dropdown drawn").rect;
    click(&ctx, &mut state, combo.center());
    let row = ctx
        .read_response(model_id("suggested-audio"))
        .expect("hub model row")
        .rect;
    click(&ctx, &mut state, row.center());

    assert_eq!(
        state.audio.selected_model.as_deref(),
        Some("suggested-audio")
    );
    assert!(state.audio.picker.download.is_none());
    assert_eq!(state.hub.downloading.len(), 0);
}

#[test]
fn load_on_a_selected_hub_model_starts_the_hub_get() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.audio.selected_model = Some("suggested-audio".into());
    state.hub.available = true;
    state.hub.entries = vec![hub_entry("suggested-audio", "Suggested audio", true)];

    frame(&ctx, &mut state);
    let load = ctx.read_response(load_id()).expect("Load button").rect;
    let actions = click_actions(&ctx, &mut state, load.center());

    assert!(matches!(
        actions.as_slice(),
        [crate::state::Action::Hub(crate::hub_state::HubAction::Get(id))]
            if id == "suggested-audio"
    ));
}

#[test]
fn load_on_a_gated_hub_model_opens_the_shared_sign_in_dialog() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.audio.selected_model = Some("gated-audio".into());
    state.hub.available = true;
    let mut gated = hub_entry("gated-audio", "Gated audio", true);
    gated.availability = Availability::NeedsSignIn;
    state.hub.entries = vec![gated];

    frame(&ctx, &mut state);
    let load = ctx.read_response(load_id()).expect("Load button").rect;
    let actions = click_actions(&ctx, &mut state, load.center());

    assert!(actions.is_empty());
    assert!(state.hf_dialog);
    assert!(state.hub.hf.attention);
}

#[test]
fn audio_get_progress_shows_download_size_stop_and_own_models_heading() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.audio.selected_model = Some("suggested-audio".into());
    state.hub.available = true;
    state.hub.entries = vec![hub_entry("suggested-audio", "Suggested audio", true)];
    state
        .hub
        .downloading
        .insert("suggested-audio".into(), (43_000_000, 100_000_000));

    let shown = visible_texts(&ctx, &mut state);

    assert!(shown.iter().any(|text| text == "Downloading 43 %"));
    assert!(shown.iter().any(|text| text == "43 of 100 MB"));
    assert!(shown.iter().any(|text| text == "Stop"));
    assert!(shown.iter().any(|text| text == "YOUR OWN MODELS"));
    assert!(!shown.iter().any(|text| text == "GET MODELS"));

    state
        .hub
        .downloading
        .insert("suggested-audio".into(), (0, 0));
    let preparing = visible_texts(&ctx, &mut state);
    assert!(preparing.iter().any(|text| text == "Preparing..."));
}

#[test]
fn the_state_word_says_loading_then_loaded() {
    let mut state = crate::view::tests::state();
    state.audio.models = vec![entry("voice-a", 2048)];
    assert_eq!(state_word(&state.audio), ("Not loaded", StateTone::Off));
    state.audio.busy = true;
    state.audio.model_op = Some(ModelOp::Loading);
    assert_eq!(state_word(&state.audio), ("Loading...", StateTone::Working));
    state.audio.busy = false;
    state.audio.model_op = None;
    state.audio.loaded_model = Some("voice-a".into());
    assert_eq!(state_word(&state.audio), ("Loaded", StateTone::Ok));
    state.audio.busy = true;
    state.audio.model_op = Some(ModelOp::Unloading);
    assert_eq!(
        state_word(&state.audio),
        ("Unloading...", StateTone::Working)
    );
    // Narrator or word-list work sets `busy` too, but does not say the model is loading.
    state.audio.model_op = None;
    assert_eq!(state_word(&state.audio), ("Loaded", StateTone::Ok));
}
