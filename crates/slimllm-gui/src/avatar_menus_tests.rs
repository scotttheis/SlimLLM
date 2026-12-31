use eframe::egui::{Context, Pos2, pos2};

use crate::avatar_state::closet::tests::home;
use crate::avatar_state::tests::settle;
use crate::state::GuiState;
use crate::tool::Tool;
use crate::view::tests::{frame, pointer, sized, state};

fn press(ctx: &Context, state: &mut GuiState, from: Pos2, to: Pos2) {
    frame(ctx, state, pointer(from, None));
    frame(ctx, state, pointer(from, Some(true)));
    for step in 1..=5 {
        frame(ctx, state, pointer(from.lerp(to, step as f32 / 5.0), None));
    }
    frame(ctx, state, pointer(to, Some(false)));
    frame(ctx, state, pointer(to, None));
}

fn open(state: &GuiState) -> [bool; 3] {
    let view = &state.avatar_view;
    [view.gestures_open, view.closet_open, view.lighting_open]
}

#[test]
fn a_drag_beside_an_open_menu_turns_the_character_and_a_click_closes_it() {
    let (_dir, kora, _) = home();
    for which in 0..3 {
        let ctx = Context::default();
        let mut state = state();
        state.select_tool(Tool::Assistant);
        state.avatar.show_once(&kora.to_string_lossy());
        settle(&mut state.avatar_view, &kora);
        let view = &mut state.avatar_view;
        view.gestures_open = which == 0;
        view.closet_open = which == 1;
        view.lighting_open = which == 2;
        for _ in 0..30 {
            frame(&ctx, &mut state, sized(1600.0, 900.0));
        }
        let before = open(&state);
        let stage = ctx
            .read_response(crate::avatar_state::stage_id())
            .unwrap()
            .rect;
        let place = pos2(stage.center().x, stage.top() + 60.0);
        press(
            &ctx,
            &mut state,
            place,
            place + eframe::egui::vec2(90.0, 0.0),
        );
        assert_eq!(open(&state), before, "{which}: a drag leaves it");
        assert!(state.avatar_view.camera.turn.abs() > 1.0, "{which}");
        press(&ctx, &mut state, place, place);
        assert_eq!(open(&state), [false; 3], "{which}: a click closes it");
    }
}
