//! Selecting lines, picking narrators before and after opening text, and the blue outline
//! on the Generate buttons.

use super::*;
use crate::audio_book::BookReply;
use crate::audio_book_table::select_all_id;
use crate::audio_gen::GenerateStep;
use crate::audio_narr_view_ids::narrator_entry_id;

fn key_a(modifiers: egui::Modifiers) -> egui::RawInput {
    let mut input = sized(1200.0, 800.0);
    input.events.push(egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    input
}

fn session(text: &str) -> Session {
    Session::from_text("New", text, BookSettings::default(), None).unwrap()
}

fn narrators(state: &GuiState) -> Vec<Option<&str>> {
    let rows = state.audio.book.rows.iter();
    rows.map(|row| row.narrator.as_deref()).collect()
}

#[test]
fn a_narrator_picked_before_the_text_is_given_to_every_imported_line() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(1);
    state.audio.book.clear_lines_confirmation = true;
    state.audio.book.confirm_clear_lines();
    click(
        &ctx,
        &mut state,
        narrator_entry_id("Morgan"),
        egui::Modifiers::NONE,
    );
    assert_eq!(state.audio.narrators.picked.as_deref(), Some("Morgan"));
    assert_eq!(
        state.audio.book.message, None,
        "no complaint about a missing book"
    );

    state.on_audio_book_reply(BookReply::ImportFinished(Ok(session("One. Two. Three."))));

    assert_eq!(narrators(&state), [Some("Morgan"); 3]);
    assert_eq!(
        state.audio.book.message.as_deref(),
        Some("Imported 3 lines.")
    );
}

#[test]
fn a_picked_narrator_of_another_model_is_not_given_to_new_lines() {
    let mut state = state_with_lines(1);
    state.audio.narrators.picked = Some("Morgan".into());
    state.audio.narrators.shown_engine = Some("other".into());
    state.on_audio_book_reply(BookReply::ImportFinished(Ok(session("One. Two."))));
    assert_eq!(narrators(&state), [None, None]);
}

#[test]
fn with_no_line_selected_a_narrator_goes_to_every_line_else_only_to_the_selected() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(3);
    click(
        &ctx,
        &mut state,
        narrator_entry_id("Avery"),
        egui::Modifiers::NONE,
    );
    assert_eq!(narrators(&state), [Some("Avery"); 3]);

    state.audio.book.selection = HashSet::from([row_id(2)]);
    click(
        &ctx,
        &mut state,
        narrator_entry_id("Morgan"),
        egui::Modifiers::NONE,
    );
    assert_eq!(
        narrators(&state),
        [Some("Avery"), Some("Morgan"), Some("Avery")]
    );
}

#[test]
fn ctrl_a_selects_every_line_even_with_the_cursor_in_a_lines_text() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(4);
    click(&ctx, &mut state, text_edit_id("2"), egui::Modifiers::NONE);
    assert_eq!(state.audio.book.selection.len(), 1);
    assert_eq!(ctx.memory(|m| m.focused()), Some(text_edit_id("2")));
    frame(&ctx, &mut state, key_a(egui::Modifiers::COMMAND));
    assert_eq!(state.audio.book.selection.len(), 4);
}

#[test]
fn ctrl_a_in_another_text_box_leaves_the_lines_alone() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(4);
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    let other = egui::Id::unique("another-text-box");
    ctx.memory_mut(|m| m.request_focus(other));
    let input = key_a(egui::Modifiers::COMMAND);
    ctx.run_ui(input, |ui| {
        ui.memory_mut(|m| m.request_focus(other));
        super::super::select_all_shortcut(ui, &mut state.audio.book);
    })
    .drop_without_applying_deltas();
    assert!(state.audio.book.selection.is_empty());
}

#[test]
fn select_all_sits_left_of_clear_lines_and_selects_every_line() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(5);
    click(&ctx, &mut state, select_all_id(), egui::Modifiers::NONE);
    assert_eq!(state.audio.book.selection.len(), 5);
    let all = ctx.read_response(select_all_id()).unwrap().rect;
    let clear = ctx.read_response(clear_lines_id()).unwrap().rect;
    assert!(all.right() <= clear.left(), "{all:?} {clear:?}");
}

#[test]
fn the_outline_follows_the_selection_and_waits_until_the_job_is_possible() {
    let mut state = state_with_lines(3);
    let set = |state: &mut GuiState, ids: &[&str]| {
        state.audio.book.selection = ids.iter().map(|id| (*id).to_owned()).collect();
    };
    state
        .audio
        .book
        .pick_narrator("1", Some("Avery".into()))
        .unwrap();
    state
        .audio
        .book
        .pick_narrator("2", Some("Avery".into()))
        .unwrap();
    assert_eq!(state.audio.next_generate(), None, "no model is loaded");

    state.audio.loaded_model = Some("fake".into());
    assert_eq!(state.audio.next_generate(), None, "line 3 has no narrator");
    set(&mut state, &["1", "2"]);
    assert_eq!(state.audio.next_generate(), Some(GenerateStep::Selected));
    set(&mut state, &["2", "3"]);
    assert_eq!(state.audio.next_generate(), None);

    set(&mut state, &["3"]);
    state.audio.assign_narrator("Morgan").unwrap();
    assert_eq!(state.audio.next_generate(), Some(GenerateStep::Selected));
    set(&mut state, &["1", "2", "3"]);
    assert_eq!(state.audio.next_generate(), Some(GenerateStep::All));
    set(&mut state, &[]);
    assert_eq!(state.audio.next_generate(), Some(GenerateStep::All));

    state.audio.generating = true;
    state.audio.generation.phase = GenState::Processing;
    assert_eq!(state.audio.next_generate(), None, "it is already running");
}

/// The Mac report of 1.0.7: "needs qwen3-tts…" ran out of its column.
#[test]
fn a_narrator_without_a_loaded_model_shows_only_its_name_inside_the_column() {
    let ctx = egui::Context::default();
    let mut state = state_with_lines(2);
    let long = "A narrator with a very long name indeed";
    state.audio.narrators.narrators[0].name = long.into();
    state.audio.narrators.set_engine(None, vec![]);
    state.audio.narrators.shown_engine = Some("fake".into());
    state.audio.assign_narrator(long).unwrap();
    for _ in 0..2 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let shown = ctx.read_response(narrator_dropdown_id("1")).unwrap().rect;
    assert!(shown.width() <= super::super::NARRATOR_WIDTH, "{shown:?}");
    let status = ctx.read_response(status_id("1")).unwrap().rect;
    assert!(shown.right() < status.left(), "{shown:?} {status:?}");
}

/// The header once stretched the table, and a narrow window then cut the Regen buttons off.
#[test]
fn the_header_never_makes_the_table_wider_than_its_pane() {
    for width in [960.0, 1100.0, 1200.0, 1600.0] {
        let ctx = egui::Context::default();
        let mut state = state_with_lines(3);
        for _ in 0..3 {
            frame(&ctx, &mut state, sized(width, 700.0));
        }
        let rect = |id| ctx.read_response(id).expect("drawn").rect;
        let pane = rect(scroll_area_id());
        let header = rect(clear_generated_id());
        let regen = rect(regen_id("1"));
        assert!(pane.right() <= width, "{width}: {pane:?}");
        assert!(
            regen.right() <= pane.right() + 1.0,
            "{width}: {regen:?} {pane:?}"
        );
        assert!(
            header.right() <= regen.left() + 4.0,
            "{width}: {header:?} {regen:?}"
        );
        let status = rect(status_id("1"));
        assert!(
            header.x_range().contains(status.center().x),
            "{width}: over its column"
        );
    }
}
