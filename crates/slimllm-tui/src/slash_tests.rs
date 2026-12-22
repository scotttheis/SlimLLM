use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use slimllm_core::client::ClientSettings;

use crate::app::{Action, App, Role};

fn app() -> App {
    App::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: None,
    })
}

fn press(app: &mut App, code: KeyCode) -> Action {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

#[test]
fn slash_opens_the_menu_and_typing_narrows_it() {
    let mut app = app();
    type_text(&mut app, "/");
    assert!(app.slash_open());
    type_text(&mut app, "cl");
    assert!(matches!(press(&mut app, KeyCode::Enter), Action::None));
    assert_eq!(app.input, "");
    assert_eq!(app.lines.last().unwrap().text, "New chat.");
}

#[test]
fn context_clear_empties_the_conversation() {
    let mut app = app();
    app.push(Role::User, "remember pear");
    type_text(&mut app, "/context");
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    assert!(app.history().is_empty());
}

#[test]
fn context_and_cd_are_handed_to_the_event_loop() {
    let mut app = app();
    type_text(&mut app, "/context");
    assert!(matches!(
        press(&mut app, KeyCode::Enter),
        Action::ShowContext
    ));
    type_text(&mut app, "/cd");
    // Enter first completes a command that takes an argument.
    assert!(matches!(press(&mut app, KeyCode::Enter), Action::None));
    assert_eq!(app.input, "/cd ");
    type_text(&mut app, "E:\\My Folder");
    match press(&mut app, KeyCode::Enter) {
        Action::ChangeDir(folder) => assert_eq!(folder, "E:\\My Folder"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_unknown_command_is_not_sent_to_the_model() {
    let mut app = app();
    type_text(&mut app, "/nope");
    assert!(matches!(press(&mut app, KeyCode::Enter), Action::None));
    assert!(app.history().is_empty());
    assert!(app.lines.last().unwrap().text.contains("Unknown command"));
}

#[test]
fn esc_closes_the_menu_without_quitting() {
    let mut app = app();
    type_text(&mut app, "/");
    assert!(matches!(press(&mut app, KeyCode::Esc), Action::None));
    assert_eq!(app.input, "");
}

#[test]
fn the_drop_down_is_drawn_above_the_message_box() {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    let mut app = app();
    type_text(&mut app, "/");
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    terminal.draw(|frame| crate::ui::draw(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    let rows: Vec<String> = (0..20)
        .map(|y| (0..80).map(|x| buffer[(x, y)].symbol()).collect())
        .collect();
    println!("{}", rows.join("\n"));
    let text = rows.join("\n");
    for part in [
        "Commands",
        "/clear",
        "/context clear",
        "/cd <folder>",
        "/exit",
    ] {
        assert!(text.contains(part), "{part} missing:\n{text}");
    }
}
