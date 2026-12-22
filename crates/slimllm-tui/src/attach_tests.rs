use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use rmcp::model::{Prompt, PromptArgument, Resource, ResourceTemplate};
use slimllm_core::client::ClientSettings;
use slimllm_mcp::client::{ServerStatus, ServerView};

use super::*;
use crate::app::Reply;

fn app() -> App {
    let mut app = App::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: Some("m".into()),
    });
    app.tools.configured = true;
    app.on_reply(
        0,
        Reply::Mcp(vec![ServerView {
            name: "mock".into(),
            status: ServerStatus::Ready,
            revision: None,
            tools: Vec::new(),
            resources: vec![
                Resource::new("mock://hello", "hello").with_size(12),
                Resource::new("mock://big", "big").with_size(300 * 1024),
            ],
            templates: vec![ResourceTemplate::new("mock://items/{id}", "item")],
            prompts: vec![Prompt::new(
                "greet",
                Some("Greets someone"),
                Some(vec![PromptArgument::new("name").with_required(true)]),
            )],
            restarts: 0,
        }]),
    );
    app
}

fn key(app: &mut App, code: KeyCode) -> Action {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ctrl(app: &mut App, c: char) -> Action {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, KeyCode::Char(c));
    }
}

fn screen(app: &App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    terminal.draw(|frame| crate::ui::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..24)
        .map(|y| {
            (0..100)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn templates_expand_with_encoding() {
    assert_eq!(
        template_vars("mock://items/{id}/{+path}?q={id}"),
        ["id", "path"]
    );
    let values = [("id".to_owned(), "a b/c".to_owned())];
    assert_eq!(
        expand_template("mock://items/{id}", &values),
        "mock://items/a%20b%2Fc"
    );
}

#[test]
fn resources_are_picked_size_checked_and_attached() {
    let mut app = app();
    ctrl(&mut app, 'r');
    let text = screen(&app);
    assert!(
        text.contains("mock://hello") && text.contains("mock://items/{id}"),
        "{text}"
    );
    assert!(text.contains("300 KiB"), "sizes are shown: {text}");
    let action = key(&mut app, KeyCode::Enter);
    let Action::ReadResource { server, uri } = action else {
        panic!("expected ReadResource, got {action:?}")
    };
    assert_eq!((server.as_str(), uri.as_str()), ("mock", "mock://hello"));
    assert!(app.pick.is_none());

    // Over the limit: refused before reading.
    ctrl(&mut app, 'r');
    key(&mut app, KeyCode::Down);
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::None));
    assert!(
        app.pick
            .as_ref()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("limit is 256 KiB")
    );

    // A template asks for its arguments.
    key(&mut app, KeyCode::Down);
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::None));
    type_text(&mut app, "42");
    let Action::ReadResource { uri, .. } = key(&mut app, KeyCode::Enter) else {
        panic!("expected ReadResource")
    };
    assert_eq!(uri, "mock://items/42");

    // The text joins the next message as a labelled block.
    app.on_reply(
        0,
        Reply::Resource(Ok(Attachment {
            server: "mock".into(),
            uri: "mock://hello".into(),
            text: "Hello, world".into(),
        })),
    );
    assert!(
        app.lines
            .last()
            .unwrap()
            .text
            .contains("Attached mock://hello")
    );
    type_text(&mut app, "What does it say?");
    let Action::Send(out) = key(&mut app, KeyCode::Enter) else {
        panic!("expected Send")
    };
    let sent = &out.request.messages.last().unwrap().content;
    assert!(
        sent.starts_with("[Attached resource mock://hello from MCP server \"mock\""),
        "{sent}"
    );
    assert!(
        sent.contains("Hello, world\n[End of resource]") && sent.ends_with("What does it say?")
    );
    assert!(app.attachments.is_empty());

    // Too large after reading, and errors (such as binary content), are reported.
    app.streaming = None;
    let big = "x".repeat(257 * 1024);
    app.on_reply(
        0,
        Reply::Resource(Ok(Attachment {
            server: "s".into(),
            uri: "u".into(),
            text: big,
        })),
    );
    assert!(app.lines.last().unwrap().text.starts_with("Not attached"));
    app.on_reply(
        0,
        Reply::Resource(Err("u is binary; only text can be attached".into())),
    );
    assert!(app.lines.last().unwrap().text.contains("binary"));
    assert!(app.attachments.is_empty());
}

#[test]
fn prompts_ask_for_required_arguments_and_insert_messages() {
    let mut app = app();
    ctrl(&mut app, 'g');
    assert!(screen(&app).contains("greet"));
    key(&mut app, KeyCode::Enter);
    assert!(matches!(key(&mut app, KeyCode::Enter), Action::None));
    assert!(
        app.pick
            .as_ref()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("'name' is required")
    );
    type_text(&mut app, "Ada");
    let Action::GetPrompt {
        server,
        name,
        arguments,
    } = key(&mut app, KeyCode::Enter)
    else {
        panic!("expected GetPrompt")
    };
    assert_eq!((server.as_str(), name.as_str()), ("mock", "greet"));
    assert_eq!(arguments, [("name".to_owned(), "Ada".to_owned())]);

    app.on_reply(
        0,
        Reply::Prompt(Ok(vec![
            (Role::Assistant, "I greet people.".into()),
            (Role::User, "Please greet Ada.".into()),
        ])),
    );
    assert_eq!(app.lines.last().unwrap().text, "I greet people.");
    assert_eq!(app.input, "Please greet Ada.");
    app.on_reply(0, Reply::Prompt(Err("Unknown prompt".into())));
    assert!(app.lines.last().unwrap().text.contains("Prompt failed"));
}
