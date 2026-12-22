use eframe::egui;

use super::{clear_id, confirm_id, conversation_id, dots_id, row_item_id};
use crate::image_state::{Confirm, ConversationRow, Doomed, ImageAction};
use crate::state::{Action, GuiState, Tool};
use crate::view::tests::{frame, pointer, sized, state};

fn row(id: &str, title: &str) -> ConversationRow {
    ConversationRow {
        id: id.into(),
        title: title.into(),
        updated: "2026-12-11T09:00:00Z".into(),
        pictures: 1,
        newest_picture: None,
    }
}

fn images(rows: Vec<ConversationRow>) -> GuiState {
    let mut state = state();
    state.image.enabled = true;
    state.select_tool(Tool::Images);
    state.image.conversations = rows;
    state
}

fn settle(ctx: &egui::Context, state: &mut GuiState) -> Vec<Action> {
    (0..4)
        .flat_map(|_| frame(ctx, state, sized(1200.0, 800.0)))
        .collect()
}

fn center(ctx: &egui::Context, id: egui::Id) -> egui::Pos2 {
    ctx.read_response(id)
        .expect("widget is drawn")
        .rect
        .center()
}

/// Clicks the widget registered under `id` and returns the actions of those frames.
fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) -> Vec<Action> {
    let mut actions = settle(ctx, state);
    let at = center(ctx, id);
    for pressed in [None, Some(true), Some(false), None] {
        actions.extend(frame(ctx, state, pointer(at, pressed)));
    }
    actions.extend(settle(ctx, state));
    actions
}

fn right_click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) {
    settle(ctx, state);
    let at = center(ctx, id);
    for pressed in [true, false] {
        let mut input = pointer(at, None);
        input.events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
        frame(ctx, state, input);
    }
    settle(ctx, state);
}

fn key(ctx: &egui::Context, state: &mut GuiState, key: egui::Key) -> Vec<Action> {
    let mut input = sized(1200.0, 800.0);
    input.events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    });
    let mut actions = frame(ctx, state, input);
    actions.extend(settle(ctx, state));
    actions
}

fn images_asked(actions: &[Action]) -> Vec<ImageAction> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Image(ImageAction::RetryCopies) => None,
            Action::Image(action) => Some(action.clone()),
            _ => None,
        })
        .collect()
}

const ITEMS: [&str; 3] = ["Open", "Rename", "Delete"];

#[test]
fn dots_and_right_click_open_the_same_items() {
    for right in [false, true] {
        let ctx = egui::Context::default();
        let mut state = images(vec![row("a", "Lighthouse")]);
        settle(&ctx, &mut state);
        assert!(ctx.read_response(row_item_id("Delete")).is_none());
        if right {
            right_click(&ctx, &mut state, conversation_id("a"));
        } else {
            click(&ctx, &mut state, dots_id("a"));
        }
        for label in ITEMS {
            let item = ctx.read_response(row_item_id(label)).expect(label);
            assert!(item.enabled(), "{label}");
        }
        let asked = images_asked(&click(&ctx, &mut state, row_item_id("Delete")));
        assert_eq!(asked, [ImageAction::AskDelete { id: "a".into() }]);
    }
}

#[test]
fn rename_saves_on_enter_and_escape_drops_it() {
    let ctx = egui::Context::default();
    let mut state = images(vec![row("a", "Lighthouse")]);
    for (end, saved) in [(egui::Key::Enter, true), (egui::Key::Escape, false)] {
        click(&ctx, &mut state, dots_id("a"));
        click(&ctx, &mut state, row_item_id("Rename"));
        assert_eq!(
            state.image.renaming,
            Some(("a".into(), "Lighthouse".into()))
        );
        let mut typing = sized(1200.0, 800.0);
        typing.events.push(egui::Event::Text("!".into()));
        frame(&ctx, &mut state, typing);
        let asked = images_asked(&key(&ctx, &mut state, end));
        assert!(state.image.renaming.is_none());
        if saved {
            let [ImageAction::Rename { id, title }] = asked.as_slice() else {
                panic!("{asked:?}");
            };
            assert_eq!(id, "a");
            assert!(title.contains('!') && title.len() == 11, "{title}");
        } else {
            assert!(asked.is_empty(), "{asked:?}");
        }
    }
}

#[test]
fn delete_is_off_while_a_picture_is_being_made_in_that_row() {
    let ctx = egui::Context::default();
    let mut state = images(vec![row("a", "Busy"), row("b", "Quiet")]);
    state.image.status.current = Some(slimllm_image::ops_types::Started {
        conversation: "a".into(),
        turn: "t1".into(),
    });
    for (id, free) in [("a", false), ("b", true)] {
        click(&ctx, &mut state, dots_id(id));
        for label in ITEMS {
            let item = ctx.read_response(row_item_id(label)).expect(label);
            assert_eq!(item.enabled(), free || label == "Open", "{id} {label}");
        }
        key(&ctx, &mut state, egui::Key::Escape);
    }
}

#[test]
fn clear_history_is_off_when_there_is_nothing() {
    let ctx = egui::Context::default();
    let mut state = images(Vec::new());
    assert!(images_asked(&click(&ctx, &mut state, clear_id())).is_empty());
    assert!(!ctx.read_response(clear_id()).expect("drawn").enabled());
    state.image.conversations = vec![row("a", "Lighthouse")];
    let asked = images_asked(&click(&ctx, &mut state, clear_id()));
    assert_eq!(asked, [ImageAction::AskClearAll]);
    // It sits at the bottom right of the list.
    let button = ctx.read_response(clear_id()).expect("drawn").rect;
    let list = ctx.read_response(conversation_id("a")).expect("drawn").rect;
    assert!(button.top() > 700.0 && button.right() > list.right() - 20.0);
}

#[test]
fn the_asking_windows_confirm_cancel_and_escape() {
    let one = Doomed::One {
        id: "a".into(),
        title: "Lighthouse".into(),
    };
    let cases = [
        (
            one.clone(),
            false,
            "Delete",
            ImageAction::Delete { id: "a".into() },
        ),
        (Doomed::All, false, "Clear", ImageAction::ClearAll),
        (one, true, "Pick folder", ImageAction::PickOutput),
    ];
    for (what, needs_folder, label, action) in cases {
        let ctx = egui::Context::default();
        let mut state = images(vec![row("a", "Lighthouse")]);
        let ask = Confirm {
            what: what.clone(),
            needs_folder,
        };

        state.image.confirm = Some(ask.clone());
        let asked = images_asked(&click(&ctx, &mut state, confirm_id("Cancel")));
        assert!(asked.is_empty() && state.image.confirm.is_none(), "{label}");

        state.image.confirm = Some(ask.clone());
        settle(&ctx, &mut state);
        let asked = images_asked(&key(&ctx, &mut state, egui::Key::Escape));
        assert!(asked.is_empty() && state.image.confirm.is_none(), "{label}");
        assert!(state.image.after_pick.is_none());

        state.image.confirm = Some(ask);
        let asked = images_asked(&click(&ctx, &mut state, confirm_id(label)));
        assert_eq!(asked, [action]);
        assert!(state.image.confirm.is_none());
        assert_eq!(state.image.after_pick, needs_folder.then_some(what));
    }
}
