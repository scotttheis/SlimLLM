use crossterm::event::{KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use slimllm_core::client::ClientSettings;

use super::*;
use crate::app::{Reply, Role};
use crate::context::ContextUse;

fn app() -> App {
    App::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: Some("m".into()),
    })
}

fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> Action {
    app.handle_key(KeyEvent::new(code, modifiers))
}

fn plain(app: &mut App, code: KeyCode) -> Action {
    press(app, code, KeyModifiers::NONE)
}

fn ctrl(app: &mut App, c: char) -> Action {
    press(app, KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn typed(text: &str) -> App {
    let mut app = app();
    app.insert_text(text);
    app
}

fn mouse(app: &mut App, kind: MouseEventKind, column: u16, row: u16) -> Action {
    app.handle_mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

fn draw(app: &App) {
    let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
    terminal.draw(|frame| crate::ui::draw(frame, app)).unwrap();
}

#[test]
fn ctrl_a_then_backspace_empties_the_box() {
    let mut app = typed("a long message");
    ctrl(&mut app, 'a');
    plain(&mut app, KeyCode::Backspace);
    assert_eq!((app.input.as_str(), app.cursor), ("", 0));
}

#[test]
fn ctrl_u_and_esc_empty_the_box_and_a_second_esc_quits() {
    let mut app = typed("one");
    ctrl(&mut app, 'u');
    assert!(app.input.is_empty());
    app.insert_text("two");
    assert!(matches!(plain(&mut app, KeyCode::Esc), Action::None));
    assert!(app.input.is_empty());
    assert!(matches!(plain(&mut app, KeyCode::Esc), Action::Quit));
}

#[test]
fn typing_replaces_a_shift_selection() {
    let mut app = typed("héllo wörld");
    for _ in 0..5 {
        press(&mut app, KeyCode::Left, KeyModifiers::SHIFT);
    }
    assert_eq!(app.selected_input().as_deref(), Some("wörld"));
    plain(&mut app, KeyCode::Char('x'));
    assert_eq!(app.input, "héllo x");
}

#[test]
fn copy_and_cut_take_the_selection_and_ctrl_c_still_quits_without_one() {
    let mut app = typed("copy me");
    press(&mut app, KeyCode::Home, KeyModifiers::SHIFT);
    assert!(matches!(ctrl(&mut app, 'c'), Action::Copy(t) if t == "copy me"));
    assert!(matches!(ctrl(&mut app, 'x'), Action::Copy(t) if t == "copy me"));
    assert!(app.input.is_empty());
    assert!(matches!(ctrl(&mut app, 'c'), Action::Quit));
}

#[test]
fn words_are_deleted_and_skipped_whole() {
    let mut app = typed("alpha beta gamma");
    press(&mut app, KeyCode::Backspace, KeyModifiers::CONTROL);
    assert_eq!(app.input, "alpha beta ");
    ctrl(&mut app, 'w');
    assert_eq!(app.input, "alpha ");
    press(&mut app, KeyCode::Left, KeyModifiers::CONTROL);
    press(&mut app, KeyCode::Delete, KeyModifiers::CONTROL);
    assert_eq!(app.input, "");
}

#[test]
fn pasted_line_breaks_become_spaces() {
    let app = typed("one\r\ntwo\n");
    assert_eq!(app.input, "one two");
}

#[test]
fn dragging_in_the_message_box_selects_text() {
    let mut app = typed("hello world");
    draw(&app);
    let inner = app.areas.get().input;
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        inner.x,
        inner.y,
    );
    mouse(
        &mut app,
        MouseEventKind::Drag(MouseButton::Left),
        inner.x + 5,
        inner.y,
    );
    mouse(
        &mut app,
        MouseEventKind::Up(MouseButton::Left),
        inner.x + 5,
        inner.y,
    );
    assert_eq!(app.selected_input().as_deref(), Some("hello"));
    plain(&mut app, KeyCode::Delete);
    assert_eq!(app.input, " world");
}

#[test]
fn dragging_in_the_chat_copies_its_text() {
    let mut app = app();
    app.lines.clear();
    app.push(Role::Assistant, "first\nsecond");
    draw(&app);
    let chat = app.areas.get().chat;
    // The three lines sit at the top: the label, then the text.
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        chat.x,
        chat.y + 1,
    );
    mouse(
        &mut app,
        MouseEventKind::Drag(MouseButton::Left),
        chat.x + 5,
        chat.y + 2,
    );
    draw(&app);
    let copied = mouse(
        &mut app,
        MouseEventKind::Up(MouseButton::Left),
        chat.x + 5,
        chat.y + 2,
    );
    assert!(matches!(copied, Action::Copy(t) if t == "first\nsecond"));
}

#[test]
fn a_nearly_full_context_is_compacted_before_the_message_goes_out() {
    let mut app = app();
    app.push(Role::User, "hi");
    app.push(Role::Assistant, "hello");
    app.context = Some(ContextUse {
        used: 95,
        size: 100,
    });
    app.insert_text("next question");
    let Action::Compact { id, .. } = plain(&mut app, KeyCode::Enter) else {
        panic!("expected a compact request");
    };
    assert!(matches!(app.follow_up(), Action::None));
    app.on_reply(id, Reply::Compacted(Ok("We greeted.".into())));
    let Action::Send(out) = app.follow_up() else {
        panic!("expected the waiting message");
    };
    assert_eq!(
        out.request.messages.last().unwrap().content,
        "next question"
    );
}

#[test]
fn a_cancelled_automatic_compaction_returns_the_message() {
    let mut app = app();
    app.push(Role::User, "hi");
    app.push(Role::Assistant, "hello");
    app.context = Some(ContextUse {
        used: 95,
        size: 100,
    });
    app.insert_text("next question");
    plain(&mut app, KeyCode::Enter);
    app.cancel();
    assert_eq!(app.input, "next question");
    assert!(matches!(app.follow_up(), Action::None));
}
