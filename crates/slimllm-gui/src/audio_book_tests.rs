use std::collections::HashSet;
use std::fs;

use slimllm_audio::book::{BookSettings, LineStatus};
use slimllm_audio::session::Session;

use super::{AudioBookState, BookClick};

fn session() -> Session {
    Session::from_text(
        "Sample",
        "First. Second. Third. Fourth. Fifth.",
        BookSettings::default(),
        Some("Reader".into()),
    )
    .unwrap()
}

fn state() -> AudioBookState {
    let mut state = AudioBookState::default();
    state.install_session(session());
    state
}

#[test]
fn installing_a_session_copies_its_name_and_rows() {
    let state = state();

    assert_eq!(state.book_name(), Some("Sample"));
    assert_eq!(state.rows.len(), 5);
    assert_eq!(state.rows[0].line_id, "1");
    assert_eq!(state.rows[0].text, "First.");
    assert_eq!(state.rows[0].narrator.as_deref(), Some("Reader"));
    assert_eq!(state.rows[0].status, LineStatus::None);
}

#[test]
fn editing_text_updates_only_the_row_copy_and_stales_its_audio() {
    let mut session = session();
    fs::write(session.audio_path("2").unwrap(), b"fake wav").unwrap();
    session
        .record_line_done("2", Some("Reader".into()), "FakeEngine".into(), 1.0)
        .unwrap();
    let mut state = AudioBookState::default();
    state.install_session(session);
    let unrelated = state.rows[0].clone();
    let version = state.row_version;

    state.edit_line_text("2", "Edited second.").unwrap();

    assert_eq!(state.rows[0], unrelated);
    assert_eq!(state.rows[1].text, "Edited second.");
    assert_eq!(state.rows[1].status, LineStatus::Stale);
    assert_eq!(state.row_version, version + 1);
}

#[test]
fn changing_a_narrator_stales_generated_audio() {
    let mut session = session();
    fs::write(session.audio_path("1").unwrap(), b"fake wav").unwrap();
    session
        .record_line_done("1", Some("Reader".into()), "FakeEngine".into(), 1.0)
        .unwrap();
    let mut state = AudioBookState::default();
    state.install_session(session);

    state
        .pick_narrator("1", Some("Other reader".into()))
        .unwrap();

    assert_eq!(state.rows[0].narrator.as_deref(), Some("Other reader"));
    assert_eq!(state.rows[0].status, LineStatus::Stale);
}

#[test]
fn plain_click_ctrl_toggle_and_shift_ranges_keep_the_expected_anchor() {
    let mut state = state();
    state.click_row("2", BookClick::default());
    assert_eq!(state.selection, HashSet::from(["2".to_owned()]));
    assert_eq!(state.anchor.as_deref(), Some("2"));

    state.click_row(
        "4",
        BookClick {
            ctrl: true,
            shift: false,
        },
    );
    assert_eq!(
        state.selection,
        HashSet::from(["2".to_owned(), "4".to_owned()])
    );
    assert_eq!(state.anchor.as_deref(), Some("2"));
    state.click_row(
        "2",
        BookClick {
            ctrl: true,
            shift: false,
        },
    );
    assert_eq!(state.selection, HashSet::from(["4".to_owned()]));

    state.click_row(
        "5",
        BookClick {
            ctrl: false,
            shift: true,
        },
    );
    assert_eq!(
        state.selection,
        HashSet::from([
            "2".to_owned(),
            "3".to_owned(),
            "4".to_owned(),
            "5".to_owned()
        ])
    );
    assert_eq!(state.anchor.as_deref(), Some("2"));
}

#[test]
fn shift_click_selects_forward_and_reverse_ranges_from_the_plain_click_anchor() {
    let mut forward = state();
    forward.click_row("2", BookClick::default());
    forward.click_row(
        "5",
        BookClick {
            ctrl: false,
            shift: true,
        },
    );
    assert_eq!(
        forward.selection,
        HashSet::from([
            "2".to_owned(),
            "3".to_owned(),
            "4".to_owned(),
            "5".to_owned()
        ])
    );

    let mut reverse = state();
    reverse.click_row("5", BookClick::default());
    reverse.click_row(
        "2",
        BookClick {
            ctrl: false,
            shift: true,
        },
    );
    assert_eq!(
        reverse.selection,
        HashSet::from([
            "2".to_owned(),
            "3".to_owned(),
            "4".to_owned(),
            "5".to_owned()
        ])
    );
}

#[test]
fn narrator_pick_applies_to_selection_or_only_the_unselected_picking_row() {
    let mut state = state();
    state.click_row("1", BookClick::default());
    state.click_row(
        "2",
        BookClick {
            ctrl: true,
            shift: false,
        },
    );
    state.pick_narrator("1", Some("New reader".into())).unwrap();
    assert_eq!(state.rows[0].narrator.as_deref(), Some("New reader"));
    assert_eq!(state.rows[1].narrator.as_deref(), Some("New reader"));
    assert_eq!(state.rows[2].narrator.as_deref(), Some("Reader"));

    state
        .pick_narrator("3", Some("Third reader".into()))
        .unwrap();
    assert_eq!(state.rows[0].narrator.as_deref(), Some("New reader"));
    assert_eq!(state.rows[1].narrator.as_deref(), Some("New reader"));
    assert_eq!(state.rows[2].narrator.as_deref(), Some("Third reader"));
}

#[test]
fn hover_changes_only_hover_state_and_does_not_rebuild_rows() {
    let mut state = state();
    state.click_row("2", BookClick::default());
    state.click_row(
        "4",
        BookClick {
            ctrl: true,
            shift: false,
        },
    );
    let rows = state.rows.clone();
    let selection = state.selection.clone();
    let anchor = state.anchor.clone();
    let version = state.row_version;

    state.set_hovered_row(Some("3".into()));

    assert_eq!(state.hovered_row.as_deref(), Some("3"));
    assert_eq!(state.rows, rows);
    assert_eq!(state.selection, selection);
    assert_eq!(state.anchor, anchor);
    assert_eq!(state.row_version, version);
}

#[test]
fn valid_book_name_renames_the_session_and_invalid_text_leaves_it_unchanged() {
    let mut state = state();

    state.edit_book_name("New title");
    assert_eq!(state.book_name(), Some("New title"));
    assert_eq!(state.book_name_text, "New title");
    assert!(state.message.is_none());

    state.edit_book_name("bad/name");
    assert_eq!(state.book_name(), Some("New title"));
    assert_eq!(state.book_name_text, "bad/name");
    assert!(
        state
            .message
            .as_deref()
            .is_some_and(|message| !message.is_empty())
    );
}

#[test]
fn failed_import_keeps_the_open_session_and_rows() {
    let mut state = state();
    let rows = state.rows.clone();
    let version = state.row_version;
    state.begin_import();

    state.finish_import(Err("plain import error".into()));

    assert_eq!(state.book_name(), Some("Sample"));
    assert_eq!(state.rows, rows);
    assert_eq!(state.row_version, version);
    assert_eq!(state.message.as_deref(), Some("plain import error"));
    assert!(!state.importing);
}

#[cfg(test)]
#[path = "audio_book_clear_tests.rs"]
mod clear_tests;
