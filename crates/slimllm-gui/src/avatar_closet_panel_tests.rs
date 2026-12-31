use eframe::egui;

use super::*;
use crate::avatar_state::closet::tests::home;
use crate::avatar_state::tests::settle;
use crate::tool::Tool;
use crate::view::tests::{frame, sized, state};

/// The Assistant tab with the character in `file`, loaded.
fn tab(file: &Path) -> (egui::Context, GuiState) {
    let mut state = state();
    state.select_tool(Tool::Assistant);
    state.avatar.show_once(&file.to_string_lossy());
    settle(&mut state.avatar_view, file);
    (egui::Context::default(), state)
}

fn frames(ctx: &egui::Context, state: &mut GuiState, size: [f32; 2]) {
    for _ in 0..30 {
        frame(ctx, state, sized(size[0], size[1]));
    }
}

fn rect(ctx: &egui::Context, id: egui::Id) -> Option<Rect> {
    ctx.read_response(id).map(|response| response.rect)
}

/// Clicks what has `id` in a window of 1200 by 800 and returns what that asked for.
fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) -> Vec<Action> {
    frames(ctx, state, [1200.0, 800.0]);
    let at = rect(ctx, id)
        .unwrap_or_else(|| panic!("{id:?} is not drawn"))
        .center();
    let mut actions = Vec::new();
    for down in [None, Some(true), Some(false), None] {
        actions.extend(frame(ctx, state, crate::view::tests::pointer(at, down)));
    }
    actions
}

#[test]
fn there_is_no_key_without_outfits_or_problems() {
    let (_dir, kora, closet) = home();
    std::fs::remove_dir_all(&closet).unwrap();
    let (ctx, mut state) = tab(&kora);
    state.avatar_view.closet_open = true;
    frames(&ctx, &mut state, [1200.0, 800.0]);
    assert_eq!(rect(&ctx, key_id()), None);
    assert_eq!(rect(&ctx, row_id(0)), None);

    // Something wrong in it is worth showing.
    std::fs::create_dir(&closet).unwrap();
    std::fs::write(closet.join("Lost.json"), "{}").unwrap();
    let (ctx, mut state) = tab(&kora);
    click(&ctx, &mut state, key_id());
    assert!(rect(&ctx, row_id(0)).is_some() && rect(&ctx, row_id(1)).is_none());
    assert!(rect(&ctx, folder_id()).is_some());
}

#[test]
fn a_click_on_an_outfit_changes_the_clothes_and_the_list_stays() {
    let (_dir, kora, _) = home();
    let (ctx, mut state) = tab(&kora);
    frames(&ctx, &mut state, [1200.0, 800.0]);
    assert_eq!(rect(&ctx, row_id(0)), None, "closed at first");
    click(&ctx, &mut state, key_id());
    let place = |at| rect(&ctx, row_id(at)).unwrap();
    assert!(place(0).right() <= place(1).left() + 0.1, "Everyday first");

    click(&ctx, &mut state, row_id(2));
    assert_eq!(state.avatar_view.wearing(), "Yoga");
    click(&ctx, &mut state, row_id(0));
    assert_eq!(state.avatar_view.wearing(), "Everyday");
    assert!(state.avatar_view.closet_open);

    let asked = click(&ctx, &mut state, folder_id());
    assert!(matches!(asked[..], [Action::ShowClosetFolder]), "{asked:?}");
    click(&ctx, &mut state, key_id());
    assert!(!state.avatar_view.closet_open);
}

#[test]
fn every_outfit_hangs_in_reach_after_a_character_with_few() {
    let (_dir, kora, closet) = home();
    let (_other, few, _) = home();
    for at in 0..14 {
        let file = |end: &str| closet.join(format!("Extra {at:02}.{end}"));
        std::fs::copy(closet.join("Yoga.glb"), file("glb")).unwrap();
        std::fs::write(file("json"), "{}").unwrap();
    }
    let (ctx, mut state) = tab(&kora);
    state.avatar_view.closet_open = true;
    let places = |ctx: &egui::Context, state: &mut GuiState| {
        frames(ctx, state, [1200.0, 800.0]);
        (0..17)
            .map_while(|at| rect(ctx, row_id(at)))
            .collect::<Vec<_>>()
    };
    let many = places(&ctx, &mut state);
    assert_eq!(many.len(), 17);
    let show = |state: &mut GuiState, file: &Path| {
        state.avatar.show_once(&file.to_string_lossy());
        settle(&mut state.avatar_view, file);
    };
    show(&mut state, &few);
    assert_eq!(places(&ctx, &mut state).len(), 3);
    show(&mut state, &kora);
    assert_eq!(places(&ctx, &mut state), many);
}

#[test]
fn the_closet_takes_the_place_of_the_chat_and_history_of_the_closet() {
    let (_dir, kora, _) = home();
    let (ctx, mut state) = tab(&kora);
    state.avatar.history_open = true;
    click(&ctx, &mut state, key_id());
    assert!(state.closet_shows() && !state.avatar.history_open);
    click(&ctx, &mut state, crate::assistant_view::history_button_id());
    assert!(!state.closet_shows() && state.avatar.history_open);
}

#[test]
fn a_shirt_has_room_for_its_name_in_a_pane_of_any_width() {
    for width in [330.0, 400.0, 600.0, 900.0, 1200.0] {
        let plan = art::Plan::new(width);
        let last = plan.place(0.0, 0.0, plan.across() - 1);
        assert!(last.right() < width, "{width}: {last}");
        assert!(last.width() >= 70.0, "{width}: {last}");
    }
    assert_eq!(art::Plan::new(600.0).across(), 6, "as in the drawing");
    assert_eq!(art::lines("Ink Silk"), ["Ink", "Silk"]);
    assert_eq!(art::lines("One two three four").len(), 2);
}

#[test]
fn opening_the_list_finds_new_files() {
    let (_dir, kora, closet) = home();
    let (ctx, mut state) = tab(&kora);
    let before = state.avatar.source().cloned();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::copy(closet.join("Yoga.glb"), closet.join("Zumba.glb")).unwrap();
    std::fs::write(closet.join("Zumba.json"), "{}").unwrap();
    click(&ctx, &mut state, key_id());
    assert_ne!(state.avatar.source().cloned(), before);
}

#[test]
fn the_keys_are_twice_as_big_and_the_closet_is_beside_the_character() {
    let (_dir, kora, _) = home();
    for size in [[900.0, 520.0], [1920.0, 1080.0]] {
        let (ctx, mut state) = tab(&kora);
        state.avatar_view.closet_open = true;
        frames(&ctx, &mut state, size);
        let there = |id| rect(&ctx, id).unwrap();
        let typed = there(crate::view_input::input_frame_id());
        let picture = there(egui::Id::unique("avatar-stage"));
        let (key, closet) = (there(key_id()), there(panel_id()));
        assert!(key.bottom() <= typed.top(), "{size:?}: {key} {typed}");
        assert!(closet.right() <= picture.left(), "{size:?}: {closet}");
        assert!(picture.contains_rect(key), "{size:?}: {key} in {picture}");
        let gestures = there(crate::avatar_gesture_panel::key_id());
        assert!(key.right() <= gestures.left(), "{size:?}: {key} {gestures}");
        assert_eq!(key.height(), gestures.height(), "{size:?}");
        let follow = there(crate::assistant_view::follow_id());
        assert!(
            !gestures.intersects(follow),
            "{size:?}: {gestures} {follow}"
        );
        assert!(size[0] < 1000.0 || key.height() >= 60.0, "{key}");
    }
}

#[test]
fn the_folder_is_the_shared_closet_or_a_new_one_of_its_own() {
    let (dir, kora, closet) = home();
    let two = dir.path().join("Kora Two.vrm");
    assert_eq!(title(&two), "Kora's closet");
    assert_eq!(crate::avatar_pick::closet_folder(&two), closet);
    std::fs::remove_dir_all(&closet).unwrap();
    assert_eq!(title(&kora), "Kora's closet");
    let own = dir.path().join("Kora Two.closet");
    assert_eq!(crate::avatar_pick::closet_folder(&two), own);
}
