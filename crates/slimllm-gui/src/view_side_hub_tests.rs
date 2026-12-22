//! The Chat model list drawn with made-up hub entries.

use eframe::egui;
use slimllm_core::engine::ModelEntry;
use slimllm_core::models::{Availability, Entry, FileSpec, Kind, Place};

use super::{FOLDER_ROW, size_text};
use crate::hub_state::HubAction;
use crate::state::{Action, GuiState};
use crate::view::tests::{frame, state};
use crate::view_side::test_popup_id_key;

const SUGGESTED: &str = "SUGGESTED FOR YOUR GRAPHICS CARD";

fn input(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 900.0),
        )),
        events,
        ..Default::default()
    }
}

fn entry(engine_id: &str, name: &str, bytes: u64, suggested: bool) -> Entry {
    Entry {
        id: name.to_lowercase(),
        kind: Kind::Chat,
        name: name.into(),
        about: String::new(),
        files: vec![FileSpec {
            path: format!("{engine_id}.gguf"),
            bytes,
            sha256: String::new(),
            url: String::new(),
        }],
        licence: String::new(),
        gated: false,
        min_vram_mib: None,
        suggested,
        place: None,
        engine_id: Some(engine_id.into()),
        page: None,
        local_bytes: None,
        availability: Availability::Download { bytes_left: bytes },
    }
}

fn found(engine_id: &str, found_in: &str) -> Entry {
    Entry {
        files: Vec::new(),
        place: Some(Place {
            path: format!("{engine_id}.gguf").into(),
            found_in: Some(found_in.into()),
        }),
        availability: Availability::Ready,
        ..entry(engine_id, engine_id, 0, false)
    }
}

/// One model of the engine, one found by the hub only, one suggested and one other.
fn hub_state() -> GuiState {
    let mut state = state();
    state.model_list.models = vec![ModelEntry {
        id: "Own-model".into(),
        status: Some("unloaded".into()),
        size_bytes: None,
    }];
    state.hub.available = true;
    state.hub.entries = vec![
        entry("Tiny-Q8", "Tiny model", 2_800_000_000, false),
        entry("Big-Q4", "Big model", 21_000_000_000, true),
        found("Nemo-Q4", "LM Studio"),
    ];
    state
}

/// Everything written in the window now, with its place.
fn texts(ctx: &egui::Context, state: &mut GuiState) -> Vec<(String, egui::Rect)> {
    fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                out.push((text.galley.text().to_owned(), text.visual_bounding_rect()));
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }
    let out = ctx.run_ui(input(Vec::new()), |ui| {
        crate::view::draw(ui, state);
    });
    let mut texts = Vec::new();
    for clipped in &out.shapes {
        collect(&clipped.shape, &mut texts);
    }
    out.drop_without_applying_deltas();
    texts
}

fn place(texts: &[(String, egui::Rect)], start: &str) -> Option<egui::Rect> {
    texts
        .iter()
        .find(|(text, _)| text.starts_with(start))
        .map(|(_, rect)| *rect)
}

fn click(ctx: &egui::Context, state: &mut GuiState, pos: egui::Pos2) -> Vec<Action> {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let moved = egui::Event::PointerMoved(pos);
    let mut actions = frame(ctx, state, input(vec![moved, button(true)]));
    actions.extend(frame(ctx, state, input(vec![button(false)])));
    for _ in 0..3 {
        actions.extend(frame(ctx, state, input(Vec::new())));
    }
    actions
}

/// Opens the model list; also returns what opening it asked for.
fn open(state: &mut GuiState) -> (egui::Context, Vec<Action>) {
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, state, input(Vec::new()));
    }
    let (_, button): (egui::Id, egui::Rect) = ctx
        .data(|d| d.get_temp(test_popup_id_key()))
        .expect("model picker drawn");
    let actions = click(&ctx, state, button.center());
    (ctx, actions)
}

#[test]
fn sections_appear_in_order_and_more_opens() {
    let mut state = hub_state();
    let (ctx, actions) = open(&mut state);
    assert!(matches!(
        actions[..],
        [Action::FetchModels, Action::Hub(HubAction::Fetch)]
    ));
    let shown = texts(&ctx, &mut state);
    let order = [
        "READY",
        "Own-model",
        "Nemo-Q4",
        SUGGESTED,
        "Big model\n21 GB",
        "More models",
        FOLDER_ROW,
    ];
    let tops: Vec<f32> = order
        .iter()
        .map(|text| {
            place(&shown, text)
                .unwrap_or_else(|| panic!("no {text}"))
                .top()
        })
        .collect();
    assert!(tops.is_sorted(), "{tops:?}");
    assert!(place(&shown, "Tiny model").is_none(), "More is closed");

    let more = place(&shown, "More models").expect("More row");
    click(&ctx, &mut state, more.center());
    let shown = texts(&ctx, &mut state);
    let tiny = place(&shown, "Tiny model\n2.8 GB").expect("More is open");
    assert!(tiny.top() > place(&shown, "More models").expect("More row").top());
    assert!(tiny.top() < place(&shown, FOLDER_ROW).expect("folder row").top());
}

#[test]
fn chat_model_rows_explain_eight_twenty_four_and_unknown_memory() {
    for (vram, card_line, small_badge, large_badge) in [
        (
            Some(8 * 1024),
            "Your graphics card: 8 GB — suggested models fit it.",
            Some("Fits your card"),
            Some("Needs about 12 GB"),
        ),
        (
            Some(24 * 1024),
            "Your graphics card: 24 GB — suggested models fit it.",
            Some("Fits your card"),
            Some("Fits your card"),
        ),
        (
            None,
            "Couldn't read your graphics card's memory — showing the smallest models.",
            None,
            None,
        ),
    ] {
        let mut state = hub_state();
        let mut small = entry("Small-Q4", "Small model", 2_000_000_000, true);
        small.min_vram_mib = Some(6 * 1024);
        let mut large = entry("Large-Q4", "Large model", 2_000_000_000, false);
        large.min_vram_mib = Some(12 * 1024);
        state.hub.gpu_vram_mib = vram;
        state.hub.entries = vec![small, large];

        let (ctx, _) = open(&mut state);
        let shown = texts(&ctx, &mut state);
        assert!(place(&shown, card_line).is_some(), "{shown:?}");
        let small_note = small_badge
            .map(|badge| format!("Small model\n2.0 GB · {badge}"))
            .unwrap_or_else(|| "Small model\n2.0 GB · not on this PC yet".into());
        assert!(place(&shown, &small_note).is_some(), "{shown:?}");

        let more = place(&shown, "More models").expect("the larger model stays available");
        click(&ctx, &mut state, more.center());
        let shown = texts(&ctx, &mut state);
        let large_note = large_badge
            .map(|badge| format!("Large model\n2.0 GB · {badge}"))
            .unwrap_or_else(|| "Large model\n2.0 GB · not on this PC yet".into());
        assert!(place(&shown, &large_note).is_some(), "{shown:?}");
    }
}

#[test]
fn a_found_model_shows_where_it_is_from() {
    let mut state = hub_state();
    let (ctx, _) = open(&mut state);
    let shown = texts(&ctx, &mut state);
    assert!(place(&shown, "Nemo-Q4\nSize unknown · from LM Studio").is_some());
    let own = shown.iter().find(|(text, _)| text.starts_with("Own-model"));
    assert!(own.is_some_and(|(text, _)| !text.contains("from")));
}

#[test]
fn choosing_a_suggested_model_selects_it_without_a_download() {
    let mut state = hub_state();
    let (ctx, _) = open(&mut state);
    let row = place(&texts(&ctx, &mut state), "Big model").expect("suggested row");
    let actions = click(&ctx, &mut state, row.center());
    assert!(actions.is_empty(), "{actions:?}");
    assert!(state.hub.downloading.is_empty());
    assert_eq!(state.settings.model.as_deref(), Some("Big-Q4"));
    assert!(state.model_list.keep_selection);
    let note = &state.lines.last().expect("a note in the chat").text;
    assert_eq!(note, "Model: Big-Q4 (not downloaded yet; press Load).");
    let shown = texts(&ctx, &mut state);
    assert!(place(&shown, "READY").is_none(), "the list closed");
    assert!(place(&shown, "Not downloaded · 21 GB").is_some());
}

#[test]
fn the_folder_row_asks_for_a_folder() {
    let mut state = hub_state();
    let (ctx, _) = open(&mut state);
    let row = place(&texts(&ctx, &mut state), FOLDER_ROW).expect("folder row");
    let actions = click(&ctx, &mut state, row.center());
    assert!(matches!(actions[..], [Action::Hub(HubAction::PickFolder)]));
}

#[test]
fn without_a_hub_the_list_is_only_the_engines_models() {
    let mut state = hub_state();
    state.hub.available = false;
    let (ctx, actions) = open(&mut state);
    assert!(matches!(actions[..], [Action::FetchModels]));
    let shown = texts(&ctx, &mut state);
    assert!(place(&shown, "Own-model").is_some());
    for text in ["READY", "Nemo-Q4", SUGGESTED, "More models", FOLDER_ROW] {
        assert!(place(&shown, text).is_none(), "{text} is shown");
    }
}

#[test]
fn a_model_the_engine_lists_is_usable_whatever_the_hub_says() {
    let mut state = hub_state();
    assert!(state.not_downloaded("Big-Q4").is_some());
    state.model_list.models[0].id = "Big-Q4".into();
    assert!(state.not_downloaded("Big-Q4").is_none());
    assert!(state.not_downloaded("Nemo-Q4").is_none());
}

#[test]
fn sizes_are_short_and_the_signs_are_in_the_fonts() {
    assert_eq!(size_text(21_300_000_000), "21 GB");
    assert_eq!(size_text(8_710_000_000), "8.7 GB");
    assert_eq!(size_text(9_970_000_000), "10 GB");
    let ctx = egui::Context::default();
    crate::theme_fonts::install(&ctx);
    ctx.run_ui(input(Vec::new()), |ui| {
        let font = egui::FontId::proportional(14.0);
        assert!(ui.fonts_mut(|fonts| fonts.has_glyphs(&font, "↓▶▼…·")));
    })
    .drop_without_applying_deltas();
}

/// Task 18.19: no model here yet and the engine ready: the suggested starter is chosen, so the
/// next click is Load. A choice already made, or a model already here, is left alone.
#[test]
fn the_suggested_starter_is_chosen_when_no_chat_model_is_here() {
    let mut state = state();
    state.hub.available = true;
    state.hub.entries = vec![
        entry("Tiny-Q8", "Tiny model", 2_800_000_000, false),
        entry("Big-Q4", "Big model", 21_000_000_000, true),
    ];
    state.settings.model = None;
    state.preselect_starter();
    assert_eq!(state.settings.model.as_deref(), Some("Big-Q4"));
    assert!(state.chosen_missing().is_some(), "Load would download it");

    state.settings.model = Some("Tiny-Q8".into());
    state.preselect_starter();
    assert_eq!(state.settings.model.as_deref(), Some("Tiny-Q8"), "kept");

    let mut here = hub_state();
    here.settings.model = None;
    here.preselect_starter();
    assert_eq!(here.settings.model, None, "a model is already here");
}
