use std::collections::HashSet;
use std::time::Instant;

use eframe::egui;
use slimllm_audio::book::BookSettings;
use slimllm_audio::narrators::{AccentTag, GenderTag, Narrator};
use slimllm_audio::session::Session;
use slimllm_audio::traits::VoiceRef;
use slimllm_audio::worker::GenState;

use super::{
    ROW_HEIGHT, clear_generated_id, clear_lines_id, clear_narrator_id, generating_spinner_id,
    line_number_id, narrator_dropdown_id, narrator_option_id, regen_id, scroll_area_id, status_id,
    text_edit_id,
};
use crate::audio_gen::AudioGenAction;
use crate::audio_state::AudioAction;
use crate::state::{Action, GuiState, Tool};
use crate::view::tests::{frame, sized};

fn state_with_lines(count: usize) -> GuiState {
    let source = (1..=count)
        .map(|number| format!("Line {number}."))
        .collect::<Vec<_>>()
        .join(" ");
    let session = Session::from_text("Table", source, BookSettings::default(), None).unwrap();
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.select_tool(Tool::Audio);
    state.audio.book.install_session(session);
    state.audio.narrators.narrators = vec![
        test_narrator(
            "Avery",
            "alice",
            [205, 65, 72, 255],
            AccentTag::Us,
            GenderTag::Female,
        ),
        test_narrator(
            "Morgan",
            "bob",
            [52, 121, 184, 255],
            AccentTag::Uk,
            GenderTag::Male,
        ),
    ];
    state
        .audio
        .narrators
        .set_engine(Some("fake".into()), vec!["alice".into(), "bob".into()]);
    state
}

fn test_narrator(
    name: &str,
    preset: &str,
    color: [u8; 4],
    accent: AccentTag,
    gender: GenderTag,
) -> Narrator {
    Narrator {
        name: name.into(),
        engine: "fake".into(),
        voice: VoiceRef::Preset(preset.into()),
        speed: 1.0,
        pitch_semitones: 0.0,
        style: None,
        color,
        accent,
        gender,
    }
}

fn row_id(number: usize) -> String {
    number.to_string()
}

fn pointer_input(
    pos: egui::Pos2,
    pressed: Option<bool>,
    modifiers: egui::Modifiers,
) -> egui::RawInput {
    let mut input = sized(1200.0, 800.0);
    input.events.push(egui::Event::PointerMoved(pos));
    if let Some(pressed) = pressed {
        input.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    input
}

fn click(
    ctx: &egui::Context,
    state: &mut GuiState,
    id: egui::Id,
    modifiers: egui::Modifiers,
) -> Vec<Action> {
    for _ in 0..2 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(id)
        .expect("widget is drawn")
        .rect
        .center();
    frame(ctx, state, pointer_input(at, Some(true), modifiers));
    let actions = frame(ctx, state, pointer_input(at, Some(false), modifiers));
    frame(ctx, state, sized(1200.0, 800.0));
    actions
}

#[test]
fn only_the_line_being_generated_shows_a_spinner_between_narrator_and_status() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(3);
    state.audio.generation.generating_line = Some(row_id(2));
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let spinner = ctx
        .read_response(generating_spinner_id(&row_id(2)))
        .expect("the generating row shows a spinner")
        .rect;
    let narrator = ctx
        .read_response(narrator_dropdown_id(&row_id(2)))
        .unwrap()
        .rect;
    let status = ctx.read_response(status_id(&row_id(2))).unwrap().rect;
    assert!(spinner.left() >= narrator.right() && spinner.right() <= status.left());
    for other in [1, 3] {
        assert!(
            ctx.read_response(generating_spinner_id(&row_id(other)))
                .is_none()
        );
    }
    state.audio.generation.generating_line = None;
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(
        ctx.read_response(generating_spinner_id(&row_id(2)))
            .is_none()
    );
}

#[test]
fn every_visible_row_has_all_columns_and_narrator_menu_has_default_and_choices() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(3);
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    for number in 1..=3 {
        let id = row_id(number);
        assert!(
            ctx.read_response(line_number_id(&id)).is_some(),
            "line {id}"
        );
        assert!(ctx.read_response(text_edit_id(&id)).is_some(), "text {id}");
        assert!(
            ctx.read_response(narrator_dropdown_id(&id)).is_some(),
            "narrator {id}"
        );
        assert!(ctx.read_response(status_id(&id)).is_some(), "status {id}");
        assert!(ctx.read_response(regen_id(&id)).is_some(), "Regen {id}");
    }
    assert!(ctx.read_response(clear_lines_id()).is_some());
    assert!(ctx.read_response(clear_narrator_id()).is_some());
    assert!(ctx.read_response(clear_generated_id()).is_some());

    click(
        &ctx,
        &mut state,
        narrator_dropdown_id("1"),
        egui::Modifiers::NONE,
    );
    assert!(
        ctx.read_response(narrator_option_id("1", "Default"))
            .is_some()
    );
    assert!(
        ctx.read_response(narrator_option_id("1", "Avery"))
            .is_some()
    );
    assert!(
        ctx.read_response(narrator_option_id("1", "Morgan"))
            .is_some()
    );
}

#[test]
fn row_regen_is_enabled_with_an_idle_loaded_engine_and_emits_a_worker_job() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(2);
    assert!(click(&ctx, &mut state, regen_id("1"), egui::Modifiers::NONE,).is_empty());

    state.audio.loaded_model = Some("fake".into());
    let actions = click(&ctx, &mut state, regen_id("1"), egui::Modifiers::NONE);
    assert!(matches!(
        actions.as_slice(),
        [Action::Audio(AudioAction::Gen(AudioGenAction::Start(
            slimllm_audio::worker::Job::Regen(id)
        )))] if id == "1"
    ));
    assert!(state.audio.generating);

    assert!(click(&ctx, &mut state, regen_id("2"), egui::Modifiers::NONE,).is_empty());
}

#[test]
fn text_click_selects_its_line_for_narrator_assignment() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(2);
    click(&ctx, &mut state, text_edit_id("2"), egui::Modifiers::NONE);
    assert_eq!(state.audio.book.selection, HashSet::from(["2".to_owned()]));

    click(
        &ctx,
        &mut state,
        crate::audio_narr_view_ids::narrator_entry_id("Avery"),
        egui::Modifiers::NONE,
    );
    assert!(state.audio.book.rows[0].narrator.is_none());
    assert_eq!(state.audio.book.rows[1].narrator.as_deref(), Some("Avery"));
    click(&ctx, &mut state, text_edit_id("1"), egui::Modifiers::NONE);
    assert_eq!(state.audio.book.selection, HashSet::from(["1".to_owned()]));
}

#[test]
fn text_editor_click_does_not_discard_a_multi_selection() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(5);
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    click(&ctx, &mut state, line_number_id("1"), egui::Modifiers::NONE);
    click(&ctx, &mut state, line_number_id("3"), egui::Modifiers::CTRL);
    let before = state.audio.book.selection.clone();

    click(&ctx, &mut state, text_edit_id("2"), egui::Modifiers::NONE);

    assert_eq!(state.audio.book.selection, before);
    assert_eq!(before, HashSet::from(["1".to_owned(), "3".to_owned()]));
}

#[test]
fn narrator_dropdown_applies_to_the_selection_or_only_its_unselected_row() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(4);
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    click(&ctx, &mut state, line_number_id("1"), egui::Modifiers::NONE);
    click(&ctx, &mut state, line_number_id("3"), egui::Modifiers::CTRL);

    click(
        &ctx,
        &mut state,
        narrator_dropdown_id("1"),
        egui::Modifiers::NONE,
    );
    click(
        &ctx,
        &mut state,
        narrator_option_id("1", "Avery"),
        egui::Modifiers::NONE,
    );
    assert_eq!(state.audio.book.rows[0].narrator.as_deref(), Some("Avery"));
    assert_eq!(state.audio.book.rows[1].narrator, None);
    assert_eq!(state.audio.book.rows[2].narrator.as_deref(), Some("Avery"));

    click(
        &ctx,
        &mut state,
        narrator_dropdown_id("2"),
        egui::Modifiers::NONE,
    );
    click(
        &ctx,
        &mut state,
        narrator_option_id("2", "Morgan"),
        egui::Modifiers::NONE,
    );
    assert_eq!(state.audio.book.rows[1].narrator.as_deref(), Some("Morgan"));
    assert_eq!(state.audio.book.rows[0].narrator.as_deref(), Some("Avery"));
    assert_eq!(state.audio.book.rows[2].narrator.as_deref(), Some("Avery"));
}

#[test]
fn clear_narrator_and_clear_generated_buttons_run_their_session_actions() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(2);
    state
        .audio
        .book
        .pick_narrator("1", Some("Avery".into()))
        .unwrap();
    state
        .audio
        .book
        .pick_narrator("2", Some("Morgan".into()))
        .unwrap();
    click(&ctx, &mut state, clear_narrator_id(), egui::Modifiers::NONE);
    assert!(
        state
            .audio
            .book
            .rows
            .iter()
            .all(|row| row.narrator.is_none())
    );

    let mut generated = state_with_lines(2);
    let shared = generated.audio.book.session_handle().expect("open session");
    let mut session = shared.lock().unwrap();
    session
        .set_line_narrator("1", Some("Avery".into()))
        .unwrap();
    let audio = session.audio_path("1").unwrap();
    std::fs::write(&audio, b"fake wav").unwrap();
    session
        .record_line_done("1", Some("Avery".into()), "FakeEngine".into(), 1.0)
        .unwrap();
    drop(session);
    generated.audio.book.refresh_worker_line("1");
    generated.audio.generating = true;
    click(
        &ctx,
        &mut generated,
        clear_generated_id(),
        egui::Modifiers::NONE,
    );
    assert_eq!(
        generated.audio.book.rows[0].status,
        slimllm_audio::book::LineStatus::Done
    );
    assert_eq!(
        generated.audio.book.message.as_deref(),
        Some("Stop generation first")
    );

    generated.audio.generating = false;
    click(
        &ctx,
        &mut generated,
        clear_generated_id(),
        egui::Modifiers::NONE,
    );
    assert_eq!(
        generated.audio.book.rows[0].status,
        slimllm_audio::book::LineStatus::None
    );
    assert!(!audio.exists());
}

#[test]
fn clear_lines_is_blocked_while_generation_is_paused() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(2);
    state.audio.generating = true;
    state.audio.generation.phase = GenState::Paused;

    click(&ctx, &mut state, clear_lines_id(), egui::Modifiers::NONE);

    assert!(!state.audio.book.clear_lines_confirmation);
    assert_eq!(
        state.audio.book.message.as_deref(),
        Some("Stop generation first")
    );
}

#[test]
fn hovering_a_scrolled_row_keeps_selection_offset_and_row_storage_unchanged() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(300);
    state.audio.book.scroll_offset_y = 180.0 * ROW_HEIGHT;
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let row_index = state.audio.book.last_visible_range.start + 1;
    let id = row_id(row_index + 1);
    let rect = ctx
        .read_response(line_number_id(&id))
        .expect("scrolled row is visible")
        .rect;
    state
        .audio
        .book
        .click_row(&id, crate::audio_book::BookClick::default());
    let selection = state.audio.book.selection.clone();
    let anchor = state.audio.book.anchor.clone();
    let version = state.audio.book.row_version;
    let offset = state.audio.book.scroll_offset_y;
    let rows_ptr = state.audio.book.rows.as_ptr();

    frame(
        &ctx,
        &mut state,
        pointer_input(rect.center(), None, egui::Modifiers::NONE),
    );

    assert_eq!(state.audio.book.hovered_row.as_deref(), Some(id.as_str()));
    assert_eq!(state.audio.book.selection, selection);
    assert_eq!(state.audio.book.anchor, anchor);
    assert_eq!(state.audio.book.row_version, version);
    assert_eq!(state.audio.book.scroll_offset_y, offset);
    assert_eq!(state.audio.book.rows.as_ptr(), rows_ptr);
}

#[test]
fn five_thousand_rows_layout_only_the_visible_screenful() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(5_000);
    frame(&ctx, &mut state, sized(1200.0, 800.0));

    assert_eq!(state.audio.book.rows.len(), 5_000);
    assert!(state.audio.book.last_visible_rows > 0);
    assert!(state.audio.book.last_visible_rows < 40);
    assert!(ctx.read_response(scroll_area_id()).is_some());
}

#[test]
#[ignore = "Run with cargo test --release -p slimllm-gui -- --ignored book_scroll_5000"]
fn book_scroll_5000() {
    const FRAMES: usize = 120;
    let ctx = egui::Context::default();
    let mut state = state_with_lines(5_000);
    let start = Instant::now();
    let mut slowest = std::time::Duration::ZERO;
    for frame_number in 0..FRAMES {
        state.audio.book.scroll_offset_y =
            (frame_number * 8) as f32 * ROW_HEIGHT % (4_900.0 * ROW_HEIGHT);
        let frame_start = Instant::now();
        frame(&ctx, &mut state, sized(1200.0, 800.0));
        slowest = slowest.max(frame_start.elapsed());
    }
    let total = start.elapsed();
    let average_ms = total.as_secs_f64() * 1000.0 / FRAMES as f64;
    println!(
        "book_scroll_5000: {FRAMES} frames, total {:.2} ms, average {:.2} ms, slowest {:.2} ms",
        total.as_secs_f64() * 1000.0,
        average_ms,
        slowest.as_secs_f64() * 1000.0
    );
    assert!(
        average_ms < 16.0,
        "average frame time was {average_ms:.2} ms"
    );
}

#[test]
fn a_long_line_stays_inside_its_own_row() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(2);
    let long = "a long line of words that has to wrap many times ".repeat(12);
    state.audio.book.edit_line_text("1", &long).unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let first = ctx.read_response(text_edit_id("1")).unwrap().interact_rect;
    let second = ctx.read_response(text_edit_id("2")).unwrap().interact_rect;
    assert!(
        first.bottom() <= second.top() && first.height() <= ROW_HEIGHT,
        "{first:?} runs into {second:?}"
    );
}

#[path = "audio_book_table_select_tests.rs"]
mod select;
