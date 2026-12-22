use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;
use slimllm_core::client::ClientSettings;
use slimllm_mcp::client::ServerRequest;
use slimllm_mcp::client::requests::{ElicitAnswer, SamplingAnswer, SamplingRequest, parse_form};
use tokio::sync::oneshot;

use crate::app::{App, Reply};

fn app() -> App {
    App::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: Some("chat-model".into()),
    })
}

fn key(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn sampling() -> (ServerRequest, oneshot::Receiver<SamplingAnswer>) {
    let (respond, answer) = oneshot::channel();
    let request = SamplingRequest {
        system: Some("Be brief.".into()),
        messages: vec![("user".into(), "Say hi".into())],
        max_tokens: 50,
        hints: vec!["model-2".into()],
    };
    (
        ServerRequest::Sampling {
            server: "srv".into(),
            request,
            respond,
        },
        answer,
    )
}

fn elicitation() -> (ServerRequest, oneshot::Receiver<ElicitAnswer>) {
    let (respond, answer) = oneshot::channel();
    let schema = json!({"type": "object", "required": ["name"],
        "properties": {"name": {"type": "string"}, "age": {"type": "integer"}}});
    let form = parse_form("Who are you?".into(), &schema);
    (
        ServerRequest::Elicitation {
            server: "srv".into(),
            form,
            respond,
        },
        answer,
    )
}

#[test]
fn sampling_is_approved_with_the_chat_model_or_refused() {
    let mut app = app();
    let (request, answer) = sampling();
    app.on_reply(0, Reply::ServerRequest(request));
    let (second, second_answer) = sampling();
    app.on_reply(0, Reply::ServerRequest(second));
    // Typing does not reach the input box while a request is open.
    key(&mut app, KeyCode::Char('x'));
    assert_eq!(app.input, "");
    key(&mut app, KeyCode::Char('y'));
    assert_eq!(
        answer.blocking_recv().unwrap(),
        SamplingAnswer::Approve {
            model: Some("chat-model".into())
        }
    );
    // The queued one is next.
    assert!(app.server_requests.active.is_some());
    key(&mut app, KeyCode::Esc);
    assert_eq!(second_answer.blocking_recv().unwrap(), SamplingAnswer::Deny);
    assert!(app.server_requests.active.is_none());
}

#[test]
fn elicitation_form_validates_then_accepts_declines_or_cancels() {
    let mut app = app();
    let (request, answer) = elicitation();
    app.on_reply(0, Reply::ServerRequest(request));
    // Fields in key order: age, name. Name is required.
    key(&mut app, KeyCode::Char('x'));
    key(&mut app, KeyCode::Enter);
    let error = app
        .server_requests
        .active
        .as_ref()
        .unwrap()
        .error
        .clone()
        .unwrap();
    assert!(error.contains("whole number"), "{error}");
    key(&mut app, KeyCode::Backspace);
    key(&mut app, KeyCode::Char('7'));
    key(&mut app, KeyCode::Tab);
    for c in "Ada".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    key(&mut app, KeyCode::Enter);
    let ElicitAnswer::Accept(values) = answer.blocking_recv().unwrap() else {
        panic!("expected accept")
    };
    assert_eq!(
        serde_json::Value::Object(values),
        json!({"age": 7, "name": "Ada"})
    );

    let (request, answer) = elicitation();
    app.on_reply(0, Reply::ServerRequest(request));
    app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
    assert_eq!(answer.blocking_recv().unwrap(), ElicitAnswer::Decline);

    let (request, answer) = elicitation();
    app.on_reply(0, Reply::ServerRequest(request));
    key(&mut app, KeyCode::Esc);
    assert_eq!(answer.blocking_recv().unwrap(), ElicitAnswer::Cancel);
}

#[test]
fn ctrl_c_still_quits_while_a_server_asks() {
    for (request, _answer) in [
        {
            let (request, answer) = sampling();
            (request, Box::new(answer) as Box<dyn std::any::Any>)
        },
        {
            let (request, answer) = elicitation();
            (request, Box::new(answer) as Box<dyn std::any::Any>)
        },
    ] {
        let mut app = app();
        app.on_reply(0, Reply::ServerRequest(request));
        let action = app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(matches!(action, crate::app::Action::Quit), "{action:?}");
    }
}
