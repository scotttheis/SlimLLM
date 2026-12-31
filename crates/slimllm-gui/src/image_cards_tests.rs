use eframe::egui::{self, PointerButton};
use slimllm_image::store_types::Input;

use super::{card_button_id, sent_picture_id};
use crate::image_preview::preview_id;
use crate::image_state::ImageAction;
use crate::state::{Action, GuiState, Tool};
use crate::view::tests::{frame, pointer, sized, state};

/// One frame; true when it put a picture of `size` on the clipboard.
fn copied(ctx: &egui::Context, state: &mut GuiState, input: egui::RawInput) -> bool {
    let mut out = ctx.run_ui(input, |ui| {
        crate::view::draw(ui, state);
    });
    let commands = std::mem::take(&mut out.platform_output.commands);
    out.drop_without_applying_deltas();
    commands
        .iter()
        .any(|c| matches!(c, egui::OutputCommand::CopyImage(picture) if picture.size == [512, 150]))
}

/// Clicks the widget under `id` with `button`; true when that copied the picture.
fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id, button: PointerButton) -> bool {
    for _ in 0..4 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(id)
        .expect("widget is drawn")
        .rect
        .center();
    let mut done = false;
    for pressed in [None, Some(true), Some(false), None] {
        let mut input = pointer(at, pressed);
        for event in &mut input.events {
            if let egui::Event::PointerButton { button: b, .. } = event {
                *b = button;
            }
        }
        done |= copied(ctx, state, input);
    }
    done
}

#[test]
fn a_finished_picture_is_copied_by_its_button_and_by_right_click() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state();
    crate::shot_images::install(&mut state, dir.path()).unwrap();
    state.select_tool(Tool::Images);
    // Only the finished turn, so it is on screen.
    state.image.current.as_mut().unwrap().turns.truncate(1);

    let ctx = egui::Context::default();
    let copy = card_button_id("Copy", "t1");
    assert!(click(&ctx, &mut state, copy, PointerButton::Primary));

    let picture = card_button_id("Picture", "t1");
    assert!(!click(&ctx, &mut state, picture, PointerButton::Secondary));
    let item = card_button_id("Copy picture", "t1");
    assert!(click(&ctx, &mut state, item, PointerButton::Primary));
    assert!(state.image.attached.len() == 2, "nothing was attached");
}

#[test]
fn a_picture_is_shown_large_until_a_click_and_a_drag_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state();
    crate::shot_images::install(&mut state, dir.path()).unwrap();
    state.select_tool(Tool::Images);
    state.image.current.as_mut().unwrap().turns.truncate(1);

    let ctx = egui::Context::default();
    let frames = |state: &mut GuiState| {
        for _ in 0..3 {
            frame(&ctx, state, sized(1200.0, 800.0));
        }
    };
    // Each pass keeps only the widgets it drew, so a closed preview has no response.
    let big = || ctx.read_response(preview_id()).map(|r| r.rect);

    let picture = card_button_id("Picture", "t1");
    click(&ctx, &mut state, picture, PointerButton::Primary);
    frames(&mut state);
    let shown = big().expect("the picture is shown large");
    assert_eq!(shown.size(), egui::vec2(512.0, 150.0));
    assert!((shown.center() - egui::pos2(600.0, 400.0)).length() < 2.0);

    // Longer than a double-click takes.
    let wait = |state: &mut GuiState| {
        for _ in 0..40 {
            frame(&ctx, state, sized(1200.0, 800.0));
        }
    };
    // A drag keeps it.
    for (x, pressed) in [
        (600.0, None),
        (600.0, Some(true)),
        (660.0, None),
        (700.0, Some(false)),
    ] {
        copied(&ctx, &mut state, pointer(egui::pos2(x, 400.0), pressed));
    }
    wait(&mut state);
    assert_eq!(big().expect("a drag keeps it").size(), shown.size());

    // A double-click zooms in, a click then only puts it back to fitted.
    for pressed in [Some(true), Some(false), Some(true), Some(false)] {
        copied(&ctx, &mut state, pointer(egui::pos2(600.0, 400.0), pressed));
    }
    wait(&mut state);
    assert!(big().expect("still there").width() > shown.width());
    click(&ctx, &mut state, preview_id(), PointerButton::Primary);
    wait(&mut state);
    assert_eq!(big().expect("still there").size(), shown.size());

    // A click on the fitted picture puts it away, and so does one beside it.
    click(&ctx, &mut state, preview_id(), PointerButton::Primary);
    wait(&mut state);
    assert!(big().is_none());
    click(&ctx, &mut state, picture, PointerButton::Primary);
    frames(&mut state);
    assert!(big().is_some());
    for pressed in [None, Some(true), Some(false), None] {
        copied(&ctx, &mut state, pointer(egui::pos2(20.0, 400.0), pressed));
    }
    frames(&mut state);
    assert!(big().is_none());
}

#[test]
fn upscale_offers_four_sizes_and_asks_for_the_one_picked() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state();
    crate::shot_images::install(&mut state, dir.path()).unwrap();
    state.select_tool(Tool::Images);
    state.image.current.as_mut().unwrap().turns.truncate(1);

    // The demo shows a picture being made; Upscale waits for that to end.
    state.image.status.state = slimllm_image::ops_types::State::Idle;
    let ctx = egui::Context::default();
    click(
        &ctx,
        &mut state,
        card_button_id("Upscale", "t1"),
        PointerButton::Primary,
    );
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    for factor in ["2x", "4x", "6x", "8x"] {
        assert!(
            ctx.read_response(card_button_id(factor, "t1")).is_some(),
            "{factor}"
        );
    }
    let at = ctx
        .read_response(card_button_id("4x", "t1"))
        .unwrap()
        .rect
        .center();
    let mut asked = Vec::new();
    for pressed in [None, Some(true), Some(false), None] {
        asked.extend(frame(&ctx, &mut state, pointer(at, pressed)));
    }
    assert!(asked.iter().any(|a| matches!(
        a,
        Action::Image(ImageAction::Upscale { turn, factor: 4 }) if turn == "t1"
    )));
}

#[test]
fn the_prompt_is_copied_by_the_button_under_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state();
    crate::shot_images::install(&mut state, dir.path()).unwrap();
    state.select_tool(Tool::Images);
    state.image.current.as_mut().unwrap().turns.truncate(1);
    let prompt = state.image.current.as_ref().unwrap().turns[0]
        .prompt
        .clone();

    let ctx = egui::Context::default();
    for _ in 0..4 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(card_button_id("Copy prompt", "t1"))
        .expect("button is drawn")
        .rect
        .center();
    let mut copied = Vec::new();
    for pressed in [None, Some(true), Some(false), None] {
        let mut out = ctx.run_ui(pointer(at, pressed), |ui| {
            crate::view::draw(ui, &mut state);
        });
        copied.extend(std::mem::take(&mut out.platform_output.commands));
        out.drop_without_applying_deltas();
    }
    assert!(copied.contains(&egui::OutputCommand::CopyText(prompt)));
}

#[test]
fn added_pictures_are_shown_beside_the_sent_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state();
    crate::shot_images::install(&mut state, dir.path()).unwrap();
    state.select_tool(Tool::Images);
    let conversation = state.image.current.as_mut().unwrap();
    conversation.turns.truncate(1);
    let file = "attached/t1-1.png".to_owned();
    let name = "photo.png".to_owned();
    conversation.turns[0].inputs = vec![Input::Attached { file, name }];

    let ctx = egui::Context::default();
    for _ in 0..4 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let rect = |id| ctx.read_response(id).expect("widget is drawn").rect;
    let picture = rect(sent_picture_id("t1", 0));
    let words = rect(card_button_id("Copy prompt", "t1"));
    assert!(picture.right() <= words.left());
    assert!(ctx.read_response(sent_picture_id("t1", 1)).is_none());
}

#[test]
fn undo_puts_the_words_back_without_overwriting_a_draft() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state();
    crate::shot_images::install(&mut state, dir.path()).unwrap();
    let image = &mut state.image;
    image.attached.clear();
    image.input.clear();
    let mut left = image.current.clone().unwrap();
    let removed = left.turns.remove(0);

    image.undone(left.clone(), &removed, Vec::new());
    assert_eq!(image.input, removed.prompt);
    assert_eq!(image.current.as_ref(), Some(&left));

    image.input = "something new".to_owned();
    image.undone(left, &removed, Vec::new());
    assert_eq!(image.input, "something new");
}

#[test]
fn a_sent_picture_opens_large_and_the_large_one_copies() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state();
    crate::shot_images::install(&mut state, dir.path()).unwrap();
    state.select_tool(Tool::Images);
    let conversation = state.image.current.as_mut().unwrap();
    conversation.turns.truncate(1);
    // The finished picture stands in for a reference picture that was sent.
    let file = conversation.turns[0].result.as_ref().unwrap().file.clone();
    let name = "photo.png".to_owned();
    conversation.turns[0].inputs = vec![Input::Attached { file, name }];

    let ctx = egui::Context::default();
    let thumbnail = sent_picture_id("t1", 0);
    assert!(!click(&ctx, &mut state, thumbnail, PointerButton::Primary));
    for _ in 0..4 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    assert!(ctx.read_response(preview_id()).is_some(), "shown large");

    assert!(!click(
        &ctx,
        &mut state,
        preview_id(),
        PointerButton::Secondary
    ));
    let item = card_button_id("Copy picture", "preview");
    assert!(click(&ctx, &mut state, item, PointerButton::Primary));
}
