use eframe::egui;

use super::{input_frame_id, input_id};
use crate::view::tests::{frame, sized, state};

/// Section 9 (16.1): a message of a few lines showed only part of its last line, and in a
/// narrow window the box ran under the right side panel.
#[test]
fn the_box_grows_with_its_lines_and_stays_inside_the_column() {
    for (width, height) in [(1100.0, 700.0), (1600.0, 900.0)] {
        for lines in [2, 6] {
            let ctx = egui::Context::default();
            let mut state = state();
            state.input = (1..=lines)
                .map(|n| format!("line {n}"))
                .collect::<Vec<_>>()
                .join("\n");
            for _ in 0..4 {
                frame(&ctx, &mut state, sized(width, height));
            }
            let boxed = ctx.read_response(input_frame_id()).expect("box").rect;
            let text = ctx.read_response(input_id()).expect("text").rect;
            let feed = ctx
                .read_response(crate::view_feed::feed_id())
                .expect("feed")
                .rect;
            assert!(
                text.bottom() <= boxed.bottom() + 0.5 && text.top() >= boxed.top() - 0.5,
                "{width}x{height}, {lines} lines: text {text:?} cut by the box {boxed:?}"
            );
            let column_right = feed.right() + crate::view_input::side_inset(feed.width());
            assert!(
                boxed.right() <= column_right + 0.5,
                "{width}x{height}: box {boxed:?} runs past the column (right {column_right})"
            );
        }
    }
}

/// Past the most rows the box scrolls instead of growing.
#[test]
fn a_long_message_stops_growing_at_the_most_rows() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.input = (1..=40).map(|n| format!("line {n}\n")).collect();
    for _ in 0..4 {
        frame(&ctx, &mut state, sized(1100.0, 700.0));
    }
    let boxed = ctx.read_response(input_frame_id()).expect("box").rect;
    let text = ctx.read_response(input_id()).expect("text").rect;
    assert!(text.height() > boxed.height(), "40 lines must scroll");
    assert!(boxed.height() < 400.0, "box {boxed:?} grew without a limit");
}
