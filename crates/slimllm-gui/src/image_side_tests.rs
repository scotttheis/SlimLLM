use eframe::egui;
use slimllm_core::models::{Availability, Entry, FileSpec, Kind};
use slimllm_image::ops::Ready;
use slimllm_image::ops_types::State as ImageStatusState;

use super::{StateTone, load_id, model_id, picker_id, side_panel, state_word, unload_id};
use crate::hub_state::{HubAction, HubReply};
use crate::image_state::{ImageAction, ImageModel};
use crate::setup_ui::{SetupAction, SetupReply};
use crate::state::{Action, GuiState};
use crate::view::tests::{pointer, sized};

fn frame(ctx: &egui::Context, state: &mut GuiState) {
    let _ = frame_actions(ctx, state);
}

fn frame_actions(ctx: &egui::Context, state: &mut GuiState) -> Vec<Action> {
    let mut actions = Vec::new();
    let output = ctx.run_ui(sized(1200.0, 800.0), |ui| {
        side_panel(ui, state, &mut actions);
    });
    output.drop_without_applying_deltas();
    actions
}

fn visible_texts(ctx: &egui::Context, state: &mut GuiState) -> Vec<String> {
    fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, out)),
            _ => {}
        }
    }

    let mut actions = Vec::new();
    let output = ctx.run_ui(sized(1200.0, 800.0), |ui| {
        side_panel(ui, state, &mut actions);
    });
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut texts);
    }
    output.drop_without_applying_deltas();
    texts
}

fn click_actions(ctx: &egui::Context, state: &mut GuiState, at: egui::Pos2) -> Vec<Action> {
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

/// Images on, with the one built-in model and the given parts installed.
fn images(ready: Ready) -> GuiState {
    let mut state = crate::view::tests::state();
    state.image.enabled = true;
    state.image.models = vec![ImageModel {
        id: "z-image".into(),
        name: "Picture model".into(),
        bytes: 24_046_781_494,
        installed: false,
        local: false,
    }];
    state.image.engine_bytes = 50_000_000;
    state.setup.available = true;
    state.image.set_ready(ready);
    state
}

const ALL: Ready = Ready {
    model: true,
    engine: true,
    cuda: true,
};

fn picture_hub_entry() -> Entry {
    Entry {
        id: "z-image".into(),
        kind: Kind::Image,
        name: "Picture model".into(),
        about: String::new(),
        files: vec![FileSpec {
            path: "z-image/weights.gguf".into(),
            bytes: 24_046_781_494,
            sha256: String::new(),
            url: String::new(),
        }],
        licence: String::new(),
        gated: false,
        min_vram_mib: Some(3 * 1024),
        suggested: true,
        place: None,
        engine_id: None,
        page: None,
        local_bytes: None,
        availability: Availability::Download {
            bytes_left: 20_000_000_000,
        },
    }
}

#[test]
fn one_model_is_listed_and_chosen() {
    let ctx = egui::Context::default();
    let mut state = images(ALL);
    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    assert_eq!(state.image.chosen_model.as_deref(), Some("z-image"));
    assert_eq!(state_word(&state), ("Not loaded".into(), StateTone::Off));
    let combo = ctx.read_response(picker_id()).expect("dropdown drawn");
    assert!(combo.enabled());
    assert!(ctx.read_response(load_id()).is_some(), "Load is present");

    // Open the list: the one model is its only row, and picking it keeps it chosen.
    click_actions(&ctx, &mut state, combo.rect.center());
    let row = ctx
        .read_response(model_id("z-image"))
        .expect("the model is listed")
        .rect;
    click_actions(&ctx, &mut state, row.center());
    assert_eq!(state.image.chosen_model.as_deref(), Some("z-image"));
}

#[test]
fn image_picker_explains_eight_twenty_four_and_unknown_memory() {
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
            Some("Minimum about 3 GB VRAM"),
        ),
    ] {
        let ctx = egui::Context::default();
        let mut state = images(ALL);
        state.hub.available = true;
        state.hub.listed = true;
        state.hub.gpu_vram_mib = vram;
        state.hub.entries = vec![picture_hub_entry()];
        frame(&ctx, &mut state);
        let combo = ctx.read_response(picker_id()).expect("dropdown drawn").rect;
        click_actions(&ctx, &mut state, combo.center());

        let shown = visible_texts(&ctx, &mut state);
        assert!(shown.iter().any(|text| text == card_line), "{shown:?}");
        let row = shown
            .iter()
            .find(|text| text.starts_with("Picture model\n"))
            .expect("the image model row is shown");
        assert!(row.contains("24 GB download"), "{row}");
        if let Some(badge) = badge {
            assert!(row.contains(badge), "{row}");
        }
    }
}

#[test]
fn load_installs_a_missing_engine() {
    let ctx = egui::Context::default();
    let mut state = images(Ready {
        engine: false,
        ..ALL
    });
    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    assert_eq!(
        state_word(&state),
        ("Missing: engine".into(), StateTone::Off)
    );
    let notice = state.image.notice.clone().unwrap_or_default();
    assert_eq!(notice, "The image engine is not installed yet.");
    let button = ctx.read_response(load_id()).expect("Load button").rect;
    let actions = click_actions(&ctx, &mut state, button.center());
    assert!(actions.iter().any(|a| matches!(
        a,
        Action::Setup(SetupAction::Images {
            engine: true,
            cuda: false
        })
    )));
    assert!(state.setup.image_job && state.setup.running);
    // The progress replaces the missing-parts note while Load stays in place.
    frame(&ctx, &mut state);
    let progress_text = visible_texts(&ctx, &mut state);
    assert!(
        progress_text
            .iter()
            .any(|text| text.starts_with("Starting the download")),
        "{progress_text:?}"
    );
    assert!(
        !progress_text
            .iter()
            .any(|text| text.contains("Waiting for the picture model list"))
    );
    assert!(ctx.read_response(load_id()).is_some());
}

#[test]
fn load_downloads_the_model_when_the_startup_hub_list_arrives_late() {
    let ctx = egui::Context::default();
    let mut state = images(Ready {
        model: false,
        engine: false,
        cuda: true,
    });
    state.setup.available = true;
    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    let button = ctx.read_response(load_id()).expect("Load button").rect;

    let first_actions = click_actions(&ctx, &mut state, button.center());
    assert!(first_actions.iter().any(|action| matches!(
        action,
        Action::Setup(SetupAction::Images {
            engine: true,
            cuda: false
        })
    )));
    assert_eq!(state.image.load_after_install.as_deref(), Some("z-image"));
    assert_eq!(
        state_word(&state),
        ("Installing...".into(), StateTone::Working)
    );

    // The app's startup hub request can finish after the user presses Load.
    state.hub.on_reply(HubReply::Entries {
        available: true,
        gpu_vram_mib: Some(8 * 1024),
        result: Ok(vec![picture_hub_entry()]),
    });
    let after_hub_actions = frame_actions(&ctx, &mut state);
    assert!(after_hub_actions.iter().any(|action| matches!(
        action,
        Action::Hub(HubAction::Get(id)) if id == "z-image"
    )));
}

#[test]
fn unavailable_hub_list_clears_waiting_load() {
    let ctx = egui::Context::default();
    let mut state = images(Ready {
        model: false,
        engine: false,
        ..ALL
    });
    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    let button = ctx.read_response(load_id()).expect("Load button").rect;

    let actions = click_actions(&ctx, &mut state, button.center());
    assert!(actions.iter().any(|action| matches!(
        action,
        Action::Setup(SetupAction::Images {
            engine: true,
            cuda: false
        })
    )));
    assert_eq!(state.image.load_after_install.as_deref(), Some("z-image"));
    assert!(!state.hub.listed);

    // Finish engine setup while the first model-list answer is still pending.
    state.setup.image_job = false;
    state.setup.on_reply(SetupReply::Finished(Ok(())));
    state.image.set_ready(Ready {
        model: false,
        engine: true,
        cuda: true,
    });
    let waiting = visible_texts(&ctx, &mut state);
    assert!(
        waiting
            .iter()
            .any(|text| text.contains("Waiting for the picture model list"))
    );

    state.hub.on_reply(HubReply::Entries {
        available: false,
        gpu_vram_mib: None,
        result: Ok(Vec::new()),
    });
    assert!(state.hub.listed);
    let actions = frame_actions(&ctx, &mut state);
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::Hub(HubAction::Get(_))))
    );
    assert_eq!(state.image.load_after_install, None);
    let visible = visible_texts(&ctx, &mut state);
    assert!(
        !visible
            .iter()
            .any(|text| text.contains("Waiting for the picture model list"))
    );
}

#[test]
fn without_the_model_list_the_engine_still_installs() {
    let ctx = egui::Context::default();
    let mut state = images(Ready {
        model: false,
        engine: false,
        cuda: true,
    });
    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    let button = ctx.read_response(load_id()).expect("Load button").rect;
    let actions = click_actions(&ctx, &mut state, button.center());
    assert!(actions.iter().any(|a| matches!(a, Action::Setup(_))));
    assert!(!actions.iter().any(|a| matches!(a, Action::Hub(_))));
}

#[test]
fn the_picker_is_disabled_while_a_picture_is_made() {
    let ctx = egui::Context::default();
    let mut state = images(ALL);
    state.image.status.state = ImageStatusState::Working;
    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    assert_eq!(
        state_word(&state),
        ("Making a picture".into(), StateTone::Working)
    );
    let combo = ctx.read_response(picker_id()).expect("dropdown drawn");
    assert!(!combo.enabled());
}

#[test]
fn load_then_unload_like_chat() {
    let ctx = egui::Context::default();
    let mut state = images(ALL);
    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    assert_eq!(state_word(&state), ("Not loaded".into(), StateTone::Off));
    let load = ctx.read_response(load_id()).expect("Load").rect;
    let unload = ctx.read_response(unload_id()).expect("Unload").rect;
    assert!(click_actions(&ctx, &mut state, unload.center()).is_empty());
    let actions = click_actions(&ctx, &mut state, load.center());
    assert!(matches!(actions[..], [Action::Image(ImageAction::Load)]));

    state.image.status.state = ImageStatusState::Loading;
    assert_eq!(
        state_word(&state),
        ("Loading...".into(), StateTone::Working)
    );
    assert!(
        state.image.unload_blocked().is_none(),
        "loading can be stopped"
    );

    state.image.status.state = ImageStatusState::Idle;
    state.image.status.loaded = true;
    state.image.status.holds_gpu = true;
    frame(&ctx, &mut state);
    assert_eq!(state_word(&state), ("Loaded".into(), StateTone::Ok));
    assert!(click_actions(&ctx, &mut state, load.center()).is_empty());
    let actions = click_actions(&ctx, &mut state, unload.center());
    assert!(matches!(actions[..], [Action::Image(ImageAction::Unload)]));
}

#[test]
fn a_model_loaded_elsewhere_shows_but_cannot_be_unloaded_here() {
    let mut state = images(ALL);
    state.image.elsewhere = true;
    assert_eq!(state_word(&state), ("Loaded".into(), StateTone::Ok));
    assert!(state.image.load_blocked().is_some());
    assert!(state.image.unload_blocked().is_some());
}

#[test]
fn the_engine_error_points_at_the_right_bar() {
    let engine = slimllm_image::ImageError::NeedsEngine.to_string();
    let pointed = crate::image_state::point_to_bar(engine);
    assert_eq!(pointed, "The image engine is not installed yet.");
    assert_eq!(crate::image_state::point_to_bar("other".into()), "other");
}

#[path = "image_side_load_tests.rs"]
mod load_tests;
