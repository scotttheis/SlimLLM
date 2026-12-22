use eframe::egui;
use slimllm_audio::book::BookSettings;
use slimllm_audio::narrators::{AccentTag, GenderTag, NarratorStore};
use slimllm_audio::session::Session;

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
fn sidebar_narrators_outline_on_hover_and_fill_when_assigned() {
    let context = egui::Context::default();
    let mut state = state();
    state.audio.narrators.shown_engine = Some("kokoro".into());
    state.audio.narrators.set_engine(None, vec![]);
    let session = Session::from_text(
        "Book",
        "First line. Second line. Third line.",
        BookSettings::default(),
        None,
    )
    .unwrap();
    state.audio.book.install_session(session);
    state.audio.book.selection = state.audio.book.rows[..2]
        .iter()
        .map(|row| row.line_id.clone())
        .collect();

    let accent = std::cell::Cell::new(egui::Color32::TRANSPARENT);
    let draw = |state: &mut GuiState, events| {
        let mut input = crate::view::tests::sized(360.0, 450.0);
        input.events = events;
        context.run_ui(input, |ui| {
            accent.set(crate::theme::colors(ui).accent);
            narrators_section(ui, state);
        })
    };
    draw(&mut state, vec![]).drop_without_applying_deltas();
    let uk = context
        .read_response(narrator_entry_id("UK Reader"))
        .unwrap()
        .rect;
    let us = context
        .read_response(narrator_entry_id("US Reader"))
        .unwrap()
        .rect;
    let uk_pos = egui::pos2(uk.right() - 4.0, uk.center().y);
    let at = |output: &egui::FullOutput, rect| {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(shape) if shape.rect == rect => {
                Some((shape.stroke.color, shape.fill))
            }
            _ => None,
        })
    };
    let over_us = draw(&mut state, vec![egui::Event::PointerMoved(us.center())]);
    let over_uk = draw(&mut state, vec![egui::Event::PointerMoved(uk_pos)]);
    let accent = accent.get();
    assert_eq!(at(&over_us, us), Some((accent, egui::Color32::TRANSPARENT)));
    assert_eq!(at(&over_uk, uk), Some((accent, egui::Color32::TRANSPARENT)));
    assert_eq!(at(&over_uk, us), None);

    let click = |state: &mut GuiState, pos| {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(state, vec![egui::Event::PointerMoved(pos), button(true)])
            .drop_without_applying_deltas();
        draw(state, vec![button(false)])
    };
    let first_click = click(&mut state, uk_pos);
    assert_eq!(at(&first_click, uk).unwrap().1, accent);
    let selected = draw(&mut state, vec![egui::Event::PointerMoved(us.center())]);
    assert_eq!(at(&selected, uk).unwrap().1, accent);
    assert_eq!(
        at(&selected, us),
        Some((accent, egui::Color32::TRANSPARENT))
    );
    for row in &state.audio.book.rows[..2] {
        assert_eq!(row.narrator.as_deref(), Some("UK Reader"));
    }
    let switch = click(&mut state, us.center());
    assert_eq!(at(&switch, us).unwrap().1, accent);
    assert_eq!(at(&switch, uk), None);
    for row in &state.audio.book.rows[..2] {
        assert_eq!(row.narrator.as_deref(), Some("US Reader"));
    }
    assert!(state.audio.book.rows[2].narrator.is_none());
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
        .run_ui(crate::view::tests::sized(1200.0, 800.0), |ui| {
            ui.scope(|ui| {
                ui.set_max_width(280.0);
                narrators_section(ui, &mut state);
            });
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
