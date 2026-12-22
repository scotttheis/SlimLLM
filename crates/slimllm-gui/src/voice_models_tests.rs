use eframe::egui;
use slimllm_core::models::{Availability, Entry, FileSpec, Kind};

use super::*;
use crate::view::tests::state;
use crate::view_voice_models::state_note;
use crate::voice_state::VoiceCommand;

fn voice_entry(id: &str, suggested: bool, availability: Availability) -> Entry {
    Entry {
        id: id.into(),
        kind: Kind::Voice,
        name: id.into(),
        about: String::new(),
        files: vec![FileSpec {
            path: format!("{id}.bin"),
            bytes: 1_000_000_000,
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
        availability,
    }
}

fn missing(bytes: u64) -> Availability {
    Availability::Download { bytes_left: bytes }
}

fn voice_state(entries: Vec<Entry>) -> GuiState {
    let mut state = state();
    state.voice.available = true;
    state.hub.available = true;
    state.hub.entries = entries;
    state
}

fn visible_voice_texts(state: &mut crate::state::GuiState) -> Vec<String> {
    fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, out)),
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    let output = ctx.run_ui(crate::view::tests::sized(1200.0, 800.0), |ui| {
        crate::view_voice_models::voice_models(ui, state, &mut Vec::new());
    });
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut texts);
    }
    output.drop_without_applying_deltas();
    texts
}

fn get(id: &str) -> Option<HubAction> {
    Some(HubAction::Get(id.into()))
}

fn cancel(id: &str) -> Option<HubAction> {
    Some(HubAction::Cancel(id.into()))
}

fn hub(action: Option<Action>) -> Option<HubAction> {
    match action {
        Some(Action::Hub(hub)) => Some(hub),
        _ => None,
    }
}

#[test]
fn turning_on_with_everything_here_starts_at_once() {
    let mut state = voice_state(vec![voice_entry("tts", true, Availability::Ready)]);
    assert_eq!(hub(state.voice_switch(true)), None);
    assert!(state.voice.is_on());
    assert!(!state.voice.getting);
}

#[test]
fn turning_on_without_a_hub_starts_as_before() {
    let mut state = voice_state(vec![voice_entry("tts", true, missing(5))]);
    state.hub.available = false;
    assert_eq!(hub(state.voice_switch(true)), None);
    assert!(state.voice.is_on());
}

#[test]
fn missing_models_come_one_after_the_other_then_voice_starts() {
    let mut state = voice_state(vec![
        voice_entry("tts", true, missing(5)),
        voice_entry("ear", true, missing(5)),
        voice_entry("extra", false, missing(5)),
    ]);
    assert_eq!(hub(state.voice_switch(true)), get("tts"));
    assert!(state.voice.getting && !state.voice.is_on());
    // Waiting for the same one is not asking twice.
    assert_eq!(hub(state.voice_get_step()), None);
    state.hub.downloading.insert("tts".into(), (1, 2));
    assert_eq!(hub(state.voice_get_step()), None);
    assert_eq!(
        state.voice_progress_word().as_deref(),
        Some("Downloading 50 %")
    );
    state.hub.downloading.clear();
    state.hub.entries[0].availability = Availability::Ready;
    assert_eq!(hub(state.voice_get_step()), get("ear"));
    state.hub.entries[1].availability = Availability::Ready;
    assert_eq!(hub(state.voice_get_step()), None);
    assert!(state.voice.is_on() && !state.voice.getting);
    assert!(state.voice.refresh_setup);
    assert!(state.voice.take_commands().contains(&VoiceCommand::Start));
}

#[test]
fn a_failed_download_ends_the_wait_without_starting() {
    let mut state = voice_state(vec![voice_entry("tts", true, missing(5))]);
    state.voice_switch(true);
    state.hub.last_error = Some("Not enough free space.".into());
    assert_eq!(hub(state.voice_get_step()), None);
    assert!(!state.voice.getting && !state.voice.is_on());
}

#[test]
fn a_model_that_needs_sign_in_opens_the_dialog() {
    let mut state = voice_state(vec![voice_entry("tts", true, Availability::NeedsSignIn)]);
    assert_eq!(hub(state.voice_switch(true)), None);
    assert!(state.hf_dialog);
    assert!(!state.voice.getting && !state.voice.is_on());
}

#[test]
fn turning_off_stops_the_download() {
    let mut state = voice_state(vec![voice_entry("tts", true, missing(5))]);
    state.voice_switch(true);
    state.hub.downloading.insert("tts".into(), (1, 2));
    assert_eq!(hub(state.voice_switch(false)), cancel("tts"));
    assert!(!state.voice.getting);
    assert_eq!(hub(state.voice_get_step()), None);
}

#[test]
fn row_buttons_get_and_stop() {
    let mut state = voice_state(vec![
        voice_entry("tts", true, missing(5)),
        voice_entry("clone", false, Availability::NeedsSignIn),
    ]);
    assert_eq!(hub(state.voice_get("tts")), get("tts"));
    assert_eq!(hub(state.voice_get("clone")), None);
    assert!(state.hf_dialog);
    state.hub.downloading.insert("tts".into(), (1, 4));
    assert_eq!(hub(state.voice_get("tts")), None);
    assert_eq!(hub(state.voice_stop_get("tts")), cancel("tts"));
}

#[test]
fn rows_say_what_state_each_model_is_in() {
    let mut state = voice_state(vec![
        voice_entry("a", true, Availability::Ready),
        voice_entry("b", true, missing(1_000_000_000)),
    ]);
    let entries = state.hub.entries.clone();
    assert_eq!(state_note(&state, &entries[0]), "1.0 GB · Ready");
    assert_eq!(
        state_note(&state, &entries[1]),
        "1.0 GB · not on this PC yet"
    );
    state.hub.downloading.insert("b".into(), (43, 100));
    assert_eq!(state_note(&state, &entries[1]), "1.0 GB · Downloading 43 %");
}

#[test]
fn voice_models_explain_eight_twenty_four_and_unknown_memory() {
    for (vram, card_line, badge) in [
        (
            Some(8 * 1024),
            "Your graphics card: 8 GB — suggested models fit it.",
            Some("Fits your card"),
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
        let mut model = voice_entry("tts", true, missing(1_000_000_000));
        model.min_vram_mib = Some(0);
        let mut state = voice_state(vec![model]);
        state.hub.gpu_vram_mib = vram;
        let shown = visible_voice_texts(&mut state);

        assert!(shown.iter().any(|text| text == card_line), "{shown:?}");
        let row = shown
            .iter()
            .find(|text| text.starts_with("tts\n"))
            .expect("the Voice model row is shown");
        assert!(row.contains("1.0 GB"), "{row}");
        if let Some(badge) = badge {
            assert!(row.contains(badge), "{row}");
        } else {
            assert!(!row.contains("Fits your card"), "{row}");
            assert!(!row.contains("Needs about"), "{row}");
        }
    }
}
