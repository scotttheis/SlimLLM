use eframe::egui;

use super::*;
use crate::audio_saved_books::{AudioSavedBooksState, SavedBookAction};
use crate::audio_words::{AudioWordsState, WordAction};
use crate::view::tests::{pointer, sized};

fn frame(
    ctx: &egui::Context,
    saved: &mut AudioSavedBooksState,
    words: &mut AudioWordsState,
    has_book: bool,
    guards: ToolsGuards<'_>,
    input: egui::RawInput,
) -> (Vec<SavedBookAction>, Vec<WordAction>) {
    let mut saved_actions = Vec::new();
    let mut word_actions = Vec::new();
    ctx.run_ui(input, |ui| {
        tools_menu(
            ui,
            saved,
            words,
            has_book,
            guards,
            &mut saved_actions,
            &mut word_actions,
        );
    })
    .drop_without_applying_deltas();
    (saved_actions, word_actions)
}

fn click(
    ctx: &egui::Context,
    saved: &mut AudioSavedBooksState,
    words: &mut AudioWordsState,
    id: egui::Id,
) -> (Vec<SavedBookAction>, Vec<WordAction>) {
    let guards = ToolsGuards::default();
    for _ in 0..2 {
        frame(ctx, saved, words, true, guards, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(id)
        .expect("button is drawn")
        .rect
        .center();
    frame(ctx, saved, words, true, guards, pointer(at, None));
    frame(ctx, saved, words, true, guards, pointer(at, Some(true)));
    let actions = frame(ctx, saved, words, true, guards, pointer(at, Some(false)));
    frame(ctx, saved, words, true, guards, pointer(at, None));
    actions
}

#[test]
fn tools_menu_renders_saved_book_and_word_replacer_buttons() {
    let ctx = egui::Context::default();
    let mut saved = AudioSavedBooksState::default();
    let mut words = AudioWordsState::default();
    let guards = ToolsGuards::default();
    frame(
        &ctx,
        &mut saved,
        &mut words,
        true,
        guards,
        sized(1200.0, 800.0),
    );

    for id in [word_replacer_id(), save_book_id(), open_saved_id()] {
        assert!(
            ctx.read_response(id).is_some(),
            "button {id:?} was not rendered"
        );
    }
}

#[test]
fn tools_buttons_emit_their_backend_requests() {
    let ctx = egui::Context::default();
    let mut saved = AudioSavedBooksState::default();
    let mut words = AudioWordsState::default();

    assert_eq!(
        click(&ctx, &mut saved, &mut words, save_book_id()),
        (vec![SavedBookAction::Save], Vec::new())
    );
    saved.busy = false;
    assert_eq!(
        click(&ctx, &mut saved, &mut words, open_saved_id()),
        (vec![SavedBookAction::OpenDialog], Vec::new())
    );
    saved.busy = false;
    assert_eq!(
        click(&ctx, &mut saved, &mut words, word_replacer_id()),
        (Vec::new(), vec![WordAction::ListNames])
    );
}

#[test]
fn busy_tools_controls_are_disabled() {
    let ctx = egui::Context::default();
    let mut saved = AudioSavedBooksState::default();
    let mut words = AudioWordsState::default();
    let guards = ToolsGuards {
        save: None,
        open: Some("Stop generation first"),
        words: Some("Stop generation first"),
    };
    frame(
        &ctx,
        &mut saved,
        &mut words,
        true,
        guards,
        sized(1200.0, 800.0),
    );

    for id in [word_replacer_id(), open_saved_id()] {
        assert!(
            ctx.read_response(id).is_some(),
            "button {id:?} was not rendered"
        );
    }
    assert!(saved.request_open_dialog(guards.open).is_none());
    assert!(words.request_open(guards.words).is_none());
    assert_eq!(saved.message.as_deref(), Some("Stop generation first"));
    assert_eq!(words.message.as_deref(), Some("Stop generation first"));
}
