use std::time::{Duration, Instant};

use eframe::egui;
use slimllm_core::window::{AvatarChange, Request};

use super::{AvatarView, source};
use crate::state::Tool;
use crate::view::tests::{frame, sized, state};

pub(crate) fn settle(view: &mut AvatarView, file: &std::path::Path) {
    let ctx = egui::Context::default();
    let wanted = source(file.to_path_buf());
    let started = Instant::now();
    view.step(&ctx, Some(&wanted));
    while view.is_loading() {
        assert!(started.elapsed() < Duration::from_secs(30), "still loading");
        std::thread::sleep(Duration::from_millis(5));
        view.step(&ctx, Some(&wanted));
    }
}

#[test]
fn a_bad_file_says_why_and_a_newer_one_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Bad.vrm");
    std::fs::write(&file, "not a character").unwrap();
    let mut view = AvatarView::default();
    settle(&mut view, &file);
    assert!(view.error().unwrap().contains("not a VRM"));
    let told = view.report(Some("Bad"), true);
    assert_eq!(told.state, "error");
    assert_eq!(view.report(Some("Bad"), false).state, "missing");
    assert_eq!(view.report(None, false).state, "none");

    std::fs::write(&file, b"glTF\x02\0\0\0").unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(5);
    let open = std::fs::File::options().write(true).open(&file).unwrap();
    open.set_modified(later).unwrap();
    settle(&mut view, &file);
    assert!(view.error().unwrap().contains("incomplete"));
    view.step(&egui::Context::default(), None);
    assert_eq!(view.error(), None);
}

#[test]
fn mcp_turns_the_character_within_the_limits_and_resets_it() {
    let mut state = state();
    let turned = AvatarChange {
        turn: Some(90.0),
        zoom: Some(99.0),
        ..AvatarChange::default()
    };
    state.apply_window_request(Request::Avatar(turned));
    let now = state.avatar_view.report(None, false);
    assert_eq!((now.turn, now.zoom), (90.0, 6.0));
    let reset = AvatarChange {
        reset_view: true,
        ..AvatarChange::default()
    };
    state.apply_window_request(Request::Avatar(reset));
    let now = state.avatar_view.report(None, false);
    assert_eq!((now.turn, now.zoom), (0.0, 1.0));
}

#[test]
fn mcp_moves_it_and_stops_it_following_the_mouse_and_that_is_remembered() {
    let ctx = egui::Context::default();
    let mut state = state();
    assert!(state.avatar_view.report(None, false).follow_mouse);
    let change = AvatarChange {
        move_x: Some(0.5),
        move_y: Some(-7.0),
        follow_mouse: Some(false),
        ..AvatarChange::default()
    };
    state.apply_window_request(Request::Avatar(change));
    let now = state.avatar_view.report(None, false);
    assert_eq!((now.move_x, now.move_y), (0.5, -1.0));
    assert!(!now.follow_mouse);
    let saved = crate::prefs::Prefs::capture(&state, &ctx);
    let mut later = crate::view::tests::state();
    saved.apply(&mut later, &ctx);
    assert!(later.avatar_view.ignore_mouse);
}

#[test]
fn a_broken_avatar_leaves_the_tab_usable() {
    let dir = tempfile::tempdir().unwrap();
    let folder = slimllm_core::avatars::folder(dir.path());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Bad.vrm"), "nonsense").unwrap();
    let ctx = egui::Context::default();
    let mut state = state();
    state.avatar.open(dir.path());
    state.avatar.choose(Some("Bad".into()));
    state.select_tool(Tool::Assistant);
    let started = Instant::now();
    while state.avatar_view.error().is_none() {
        assert!(started.elapsed() < Duration::from_secs(30), "no message");
        frame(&ctx, &mut state, sized(1280.0, 800.0));
        std::thread::sleep(Duration::from_millis(5));
    }
    frame(&ctx, &mut state, sized(1280.0, 800.0));
    let button = crate::view_switches::assistant_button_id();
    assert!(ctx.read_response(button).is_some());
}

#[test]
fn pausing_works_over_mcp_and_with_the_switch_and_is_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let folder = slimllm_core::avatars::folder(dir.path());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Kyle.vrm"), "nonsense").unwrap();
    let ctx = egui::Context::default();
    let mut state = state();
    state.avatar.open(dir.path());
    state.select_tool(Tool::Assistant);
    let pause = |paused| {
        Request::Avatar(AvatarChange {
            paused: Some(paused),
            ..AvatarChange::default()
        })
    };
    state.apply_window_request(pause(true));
    assert!(state.avatar_view.report(None, false).paused);
    // Another change leaves it alone.
    state.apply_window_request(Request::Avatar(AvatarChange::default()));
    assert!(state.avatar_view.paused);
    let saved = crate::prefs::Prefs::capture(&state, &ctx);
    state.apply_window_request(pause(false));
    saved.apply(&mut state, &ctx);
    assert!(state.avatar_view.paused, "after a restart");

    let click = |state: &mut crate::state::GuiState| {
        for _ in 0..8 {
            frame(&ctx, state, sized(1280.0, 1400.0));
        }
        let at = ctx.read_response(crate::avatar_pick::pause_id()).unwrap();
        for down in [None, Some(true), Some(false), None] {
            let mut input = crate::view::tests::pointer(at.rect.center(), down);
            input.screen_rect = sized(1280.0, 1400.0).screen_rect;
            frame(&ctx, state, input);
        }
    };
    click(&mut state);
    assert!(state.avatar_view.paused, "no avatar, nothing to switch");
    state.avatar.choose(Some("Kyle".into()));
    click(&mut state);
    assert!(!state.avatar_view.paused);
}

#[test]
fn the_left_button_turns_it_the_right_one_moves_it_and_the_key_frees_its_eyes() {
    use egui::PointerButton::{Primary, Secondary};
    let kyle =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/avatar/kyle/kyle.vrm");
    if !kyle.is_file() {
        return;
    }
    let ctx = egui::Context::default();
    let mut state = state();
    state.select_tool(Tool::Assistant);
    state.avatar.show_once(&kyle.to_string_lossy());
    let place = |ctx: &egui::Context, id| ctx.read_response(id).map(|seen| seen.rect);
    let started = Instant::now();
    while place(&ctx, super::stage_id()).is_none() {
        assert!(started.elapsed() < Duration::from_secs(60), "not shown");
        frame(&ctx, &mut state, sized(1280.0, 800.0));
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..8 {
        frame(&ctx, &mut state, sized(1280.0, 800.0));
    }
    let stage = place(&ctx, super::stage_id()).unwrap();
    let key = place(&ctx, crate::assistant_view::follow_id()).unwrap();
    assert!(stage.contains_rect(key));
    assert!(stage.right() - key.right() < 20.0 && key.top() - stage.top() < 20.0);

    let hold = |state: &mut crate::state::GuiState, button, from: egui::Pos2, by| {
        for (pos, pressed) in [(from, true), (from + by, true), (from + by, false)] {
            let mut input = sized(1280.0, 800.0);
            input.events.push(egui::Event::PointerMoved(pos));
            if pos == from || !pressed {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            frame(&ctx, state, input);
        }
        frame(&ctx, state, sized(1280.0, 800.0));
    };
    let half = stage.size() * 0.5;
    hold(&mut state, Secondary, stage.center(), half * 0.5);
    let camera = state.avatar_view.camera;
    assert!((camera.shift[0] - 0.5).abs() < 0.01, "{camera:?}");
    assert!((camera.shift[1] + 0.5).abs() < 0.01, "{camera:?}");
    assert_eq!((camera.turn, camera.tilt), (0.0, 0.0));
    // It feels that: moved to the right, its head stays behind for a moment.
    let head = |state: &crate::state::GuiState| match &state.avatar_view.now {
        super::Now::Shown(_, shown) => shown.alive.pose.position(shown.model.bones["head"]).x,
        _ => panic!("no character"),
    };
    let mut furthest = 0.0_f32;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(20));
        frame(&ctx, &mut state, sized(1280.0, 800.0));
        furthest = furthest.min(head(&state));
    }
    assert!(furthest < -0.03, "{furthest}");
    hold(&mut state, Primary, stage.center(), egui::vec2(60.0, 0.0));
    let turned = state.avatar_view.camera;
    assert_eq!(turned.shift, camera.shift);
    assert!((turned.turn + 30.0).abs() < 0.01, "{turned:?}");

    for ignored in [true, false] {
        let input = |down| {
            let mut input = crate::view::tests::pointer(key.center(), down);
            input.screen_rect = sized(1280.0, 800.0).screen_rect;
            input
        };
        for down in [None, Some(true), Some(false), None] {
            frame(&ctx, &mut state, input(down));
        }
        assert_eq!(state.avatar_view.ignore_mouse, ignored);
    }
    assert_eq!(
        state.avatar_view.camera, turned,
        "the key is not the character"
    );
}
