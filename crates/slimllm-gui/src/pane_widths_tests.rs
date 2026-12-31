use eframe::egui::{self, containers::panel::PanelState};
use slimllm_core::panes::PaneTab;

use super::{PaneWidths, RIGHT_EDGES, right_pane};
use crate::state::GuiState;
use crate::theme::{self, LEFT_WIDTH, RIGHT_WIDTH};
use crate::tool::Tool;
use crate::view::tests::{frame, pointer, sized, state};

fn all_dragged() -> PaneWidths {
    PaneWidths {
        chats: Some(300.0),
        audio_left: Some(350.0),
        images_list: Some(250.0),
        chat_side: Some(420.0),
        audio_side: Some(430.0),
        images_side: Some(440.0),
        assistant_left: Some(500.0),
        assistant_side: Some(450.0),
    }
}

#[test]
fn reset_clears_only_that_tabs_widths() {
    let all = all_dragged();
    let mut widths = all;
    widths.reset(PaneTab::Chat);
    let expected = PaneWidths {
        chats: None,
        chat_side: None,
        ..all
    };
    assert_eq!(widths, expected);
    widths.reset(PaneTab::Images);
    assert_eq!(
        widths,
        PaneWidths {
            images_list: None,
            images_side: None,
            ..expected
        }
    );
    widths.reset(PaneTab::Audio);
    widths.reset(PaneTab::Assistant);
    assert_eq!(widths, PaneWidths::default());
}

fn width_of(ctx: &egui::Context, name: &'static str) -> f32 {
    // The id egui gives a panel drawn in the window's root `Ui`.
    let mut found = None;
    ctx.run_ui(sized(1200.0, 800.0), |ui| {
        let id = ui.scope_id().with_salt(egui::IdSalt::new(name));
        found = PanelState::load(ui.ctx(), id).map(|s| s.size().x);
    })
    .drop_without_applying_deltas();
    found.expect("the pane was drawn")
}

fn draw(ctx: &egui::Context, state: &mut GuiState) {
    for _ in 0..3 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
}

fn click_default(ctx: &egui::Context, state: &mut GuiState) {
    // `width_of` ran an empty frame; draw the window again so the button is known.
    draw(ctx, state);
    let at = ctx
        .read_response(crate::view_widgets::default_button_id())
        .expect("the right pane has a Default button")
        .rect
        .center();
    for down in [None, Some(true), Some(false)] {
        frame(ctx, state, pointer(at, down));
    }
}

#[test]
fn the_button_opens_the_panes_at_their_defaults_right_away() {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut state = state();
    state.tool = Tool::Chat;
    state.pane_widths = all_dragged();
    draw(&ctx, &mut state);
    assert_eq!(width_of(&ctx, "chats"), 300.0);
    // A scrolling panel rounds its width by a fraction of a pixel.
    assert!((width_of(&ctx, "side") - 420.0).abs() < 1.0);
    click_default(&ctx, &mut state);
    draw(&ctx, &mut state);
    assert_eq!(width_of(&ctx, "chats"), LEFT_WIDTH);
    assert_eq!(width_of(&ctx, "side"), RIGHT_WIDTH);
    assert_eq!(
        state.pane_widths,
        PaneWidths {
            chats: None,
            chat_side: None,
            ..all_dragged()
        }
    );
}

#[test]
fn a_right_pane_saves_its_width_after_a_drag_of_its_edge_only() {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut state = state();
    state.tool = Tool::Chat;
    draw(&ctx, &mut state);
    // A click in the middle of the window saves nothing.
    let middle = egui::pos2(600.0, 400.0);
    for down in [None, Some(true), Some(false)] {
        frame(&ctx, &mut state, pointer(middle, down));
    }
    assert_eq!(state.pane_widths.chat_side, None);
    let edge = egui::pos2(1200.0 - width_of(&ctx, "side"), 400.0);
    draw(&ctx, &mut state);
    let to = edge - egui::vec2(60.0, 0.0);
    frame(&ctx, &mut state, pointer(edge, None));
    frame(&ctx, &mut state, pointer(edge, Some(true)));
    frame(&ctx, &mut state, pointer(to, None));
    frame(&ctx, &mut state, pointer(to, None));
    frame(&ctx, &mut state, pointer(to, Some(false)));
    let saved = state.pane_widths.chat_side.expect("the drag was saved");
    assert!(saved > RIGHT_WIDTH + 40.0, "{saved}");
}

#[test]
fn the_bottom_row_fits_the_narrowest_right_pane_on_one_line() {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    // The narrowest pane minus the frame's margins.
    let inner = crate::theme::SIDE_MIN - 2.0 * crate::theme::SP3;
    let mut row = egui::Rect::NOTHING;
    for _ in 0..3 {
        ctx.run_ui(sized(800.0, 600.0), |ui| {
            let area = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(inner, 100.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                crate::view_widgets::theme_row(ui);
                row = ui.min_rect();
            });
        })
        .drop_without_applying_deltas();
    }
    let button = ctx
        .read_response(crate::view_widgets::default_button_id())
        .expect("drawn")
        .rect;
    assert!(row.width() <= inner + 0.5, "row is {} wide", row.width());
    assert!(row.height() < 40.0, "row is {} high", row.height());
    assert!(button.right() <= 10.0 + inner + 0.5, "{button:?}");
}

#[test]
fn a_right_pane_returns_after_a_narrow_frame() {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut saved = None;
    let mut open = true;

    ctx.run_ui(sized(600.0, 500.0), |ui| {
        right_pane(
            ui,
            "narrow-then-wide",
            theme::CENTER_MIN,
            0.0,
            &mut saved,
            &mut open,
            |_| {},
        );
    })
    .drop_without_applying_deltas();
    assert!(
        open,
        "a narrow frame should hide the pane without closing it"
    );

    ctx.run_ui(sized(1300.0, 800.0), |ui| {
        right_pane(
            ui,
            "narrow-then-wide",
            theme::CENTER_MIN,
            0.0,
            &mut saved,
            &mut open,
            |_| {},
        );
    })
    .drop_without_applying_deltas();
    assert!(
        open,
        "the pane should still be open after the window gets wider"
    );
    assert!((width_of(&ctx, "narrow-then-wide") - RIGHT_WIDTH).abs() < 1.0);
}

#[test]
fn a_pane_that_needs_more_stays_closed_until_it_fits() {
    let shown = |edges: f32, spare: f32| {
        let ctx = egui::Context::default();
        let size = egui::vec2(theme::CENTER_MIN + theme::RIGHT_MIN + spare, 600.0);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let mut drawn = false;
        ctx.run_ui(input, |ui| {
            let (center, contents) = (theme::CENTER_MIN, |_: &mut egui::Ui| drawn = true);
            right_pane(ui, "edges", center, edges, &mut None, &mut true, contents);
        })
        .drop_without_applying_deltas();
        drawn
    };
    assert!(shown(0.0, 1.0));
    assert!(
        !shown(RIGHT_EDGES, RIGHT_EDGES - 1.0),
        "it would be cut off"
    );
    assert!(shown(RIGHT_EDGES, RIGHT_EDGES + 1.0));
}
